# PHASE 4 — `libqnxcompat` (Linux API Compatibility Library)
### Deep Elaboration — All Sub-Phases, Algorithms, Technical Decisions & Everything You Need to Know

---

## PHASE 4.1 — Design Philosophy & Goals

### 4.1.1 — What `libqnxcompat` Is
`libqnxcompat` is a standalone C library that runs **on QNX 8.0** and provides implementations of Linux APIs that do not exist on QNX. When a Linux project is being ported to QNX and it uses `epoll`, `eventfd`, `timerfd`, `memfd_create`, `getrandom`, `accept4`, `pipe2`, or `sched_setaffinity`, the developer has two choices: rewrite every call site in the source code, or link against `libqnxcompat` and get those APIs for free. This library enables the second choice.

This is fundamentally different from a compatibility layer that runs Linux binaries on QNX. `libqnxcompat` is a **source-level compatibility layer** — the ported project is recompiled for QNX using `qcc`, but it links against `libqnxcompat` to satisfy its dependency on Linux-specific APIs. The end result is a native QNX binary that happens to use familiar Linux APIs.

### 4.1.2 — Why This Is a Key Technical Differentiator
Every other submission in the hackathon that attempts porting does one of two things:
1. **Patches each file** to remove the Linux API call and replace it with native QNX code — this works but produces a fork that diverges from upstream and is hard to maintain
2. **Gives up on complex projects** because they depend on too many Linux-only APIs

`libqnxcompat` enables a third approach: **keep the upstream code nearly unchanged, satisfy the missing APIs through the library**. This is how the Linux kernel compatibility layers, the BSD compat layers, and Cygwin work — it is a proven, industrially validated approach. No other hackathon submission has this. It is architecturally superior and judges who understand systems software will recognize it immediately.

### 4.1.3 — The Two-Mode Design
`libqnxcompat` is designed to work in two modes, corresponding to the two fix strategies in `foundry port`:

**Shim Mode (preferred for minimal code change):**
The ported project includes `libqnxcompat` headers and links against the library. The Linux API calls in the source remain exactly as written — `epoll_create1()`, `eventfd()`, `timerfd_create()`, etc. These calls resolve at link time to the `libqnxcompat` implementations. Zero source changes needed for the APIs covered by the library.

**Reference Mode (for understanding, not production):**
The library serves as a reference implementation showing exactly how each Linux API maps to QNX native APIs. A developer doing a full port who wants to understand how to rewrite the calls can study the library implementation to understand the correct QNX equivalent.

### 4.1.4 — Design Principles
- **Behavioral fidelity over performance** — the emulation must behave correctly according to the Linux man pages, even if it is not as fast as a native Linux implementation. Correctness is non-negotiable; micro-optimizations can come later.
- **No silent failures** — if an emulated API receives arguments or is used in a way that cannot be correctly emulated on QNX, it must set `errno` to an appropriate value and return an error. It must never silently do the wrong thing.
- **Thread safety** — all emulated APIs must be thread-safe to the same level as their Linux counterparts. Linux's `epoll_ctl()` can be called from multiple threads simultaneously — so must the emulation.
- **Resource hygiene** — every emulated API that allocates resources must release them correctly when the corresponding close/destroy API is called. No leaks.
- **Minimal footprint** — this runs on embedded QNX targets where memory is a resource. The library must be small. No heavy dependencies. No dynamic memory allocation in the hot path where avoidable.
- **Linkage flexibility** — provided as both a static library (for single-binary deployments, common in embedded) and a shared library (for environments where multiple processes use it and sharing the code matters)

### 4.1.5 — What libqnxcompat Does NOT Try to Do
Setting clear boundaries is as important as the design goals:
- Does NOT emulate the Linux kernel's `inotify` file watching API (too complex, too different from QNX's ionotify model)
- Does NOT emulate Linux-specific socket options like `TCP_FASTOPEN` (these are network stack features, not portable via a library)
- Does NOT emulate Linux kernel interfaces (`/proc`, `/sys` filesystem entries)
- Does NOT provide Linux binary compatibility (this is source-level only)
- Does NOT attempt to emulate `fork()` behavior differences (deep semantic difference between Linux and QNX)
- Does NOT emulate Linux-specific memory management (`madvise` flags, `MAP_POPULATE`, etc.)

These exclusions are documented explicitly so users know what they can and cannot rely on.

---

## PHASE 4.2 — API Coverage Analysis

### 4.2.1 — Why These Eight API Groups Were Chosen
The eight API groups covered by `libqnxcompat` were selected by analyzing the 37-rule fix database and identifying which missing APIs appear most frequently in real Linux projects:

**Frequency analysis of missing APIs in Linux→QNX ports:**
1. `epoll` — appears in virtually every project that does network I/O or event-driven programming. Used by: nginx, Redis, Node.js, libuv, libev, libevent, Boost.Asio.
2. `eventfd` — used extensively in modern Linux async I/O frameworks. Used by: libuv, io_uring wrappers, gRPC, any project using `std::async` on Linux.
3. `timerfd` — the standard Linux way to integrate timers with event loops. Used by: systemd-inspired service frameworks, libev, any project using timer-based rate limiting.
4. `memfd_create` — used for anonymous shared memory and for creating file-backed memory regions without filesystem artifacts. Used by: container runtimes, IPC frameworks, some allocators.
5. `getrandom` / `accept4` / `pipe2` / `MSG_NOSIGNAL` — these four appear as a cluster because they are "convenience syscalls" that wrap functionality available through other means. They appear together in almost every project that cares about portability — and projects that use one tend to use all of them.
6. `sched_setaffinity` — used by any project that does CPU pinning for real-time or performance reasons. QNX has an equivalent but with a completely different API.

### 4.2.2 — Linux API Fidelity Requirements
For each emulated API, the fidelity standard is: **all behaviors documented in the Linux man page that are exercised by real applications must work correctly**. Behaviors that are undocumented, implementation-specific, or only exercisable via `/proc` are explicitly not emulated.

The fidelity analysis for each API (what must work, what is explicitly not supported):

**epoll:** Must support single-shot (`EPOLLONESHOT`), edge-triggered (`EPOLLET`), and level-triggered modes; must support adding/modifying/deleting descriptors while the epoll instance is in use; must support calling `epoll_wait` from multiple threads simultaneously on the same epoll fd. NOT supported: `EPOLLEXCLUSIVE` (Linux 4.5+, rare, complex), `epollfd` nesting (epoll monitoring another epoll fd).

**eventfd:** Must support both semaphore mode (`EFD_SEMAPHORE`) and counter mode (default); must support non-blocking mode (`EFD_NONBLOCK`); must correctly implement the counter overflow behavior (wrapping at `UINT64_MAX - 1`). NOT supported: eventfd with `EFD_CLOEXEC` having cross-exec semantics (irrelevant on QNX which handles exec differently).

**timerfd:** Must support both `CLOCK_REALTIME` and `CLOCK_MONOTONIC`; must support absolute and relative time (`TFD_TIMER_ABSTIME`); must support reading the expiration count correctly when multiple expirations have occurred; must work with `select`/`poll`/`epoll` for readability. NOT supported: `TFD_TIMER_CANCEL_ON_SET` (clock discontinuity handling — not relevant in QEMU development environments).

**memfd_create:** Must create an anonymous file that can be sized with `ftruncate`, mapped with `mmap`, and passed to other processes via file descriptor passing. Must support `MFD_CLOEXEC`. NOT supported: `MFD_ALLOW_SEALING` and `MFD_HUGETLB` (Linux-specific memory management features).

**getrandom:** Must return cryptographically random bytes; must support `GRND_NONBLOCK` flag; must handle the case where the buffer is larger than the atomic read size (loop internally). NOT supported: `GRND_RANDOM` flag (Linux-specific entropy pool distinction).

**accept4:** Must atomically set `SOCK_NONBLOCK` and `SOCK_CLOEXEC` on the new socket. The atomicity guarantee is relaxed on QNX (the two operations are separate `fcntl` calls) — this is documented as a known behavioral difference.

**pipe2:** Must support `O_NONBLOCK` and `O_CLOEXEC` flags. Same atomicity note as `accept4`.

**MSG_NOSIGNAL:** Must prevent `SIGPIPE` from being delivered when sending on a broken connection. The QNX implementation suppresses `SIGPIPE` for the duration of the send call.

**sched_setaffinity:** Must accept a CPU affinity mask and restrict the calling thread to the specified CPUs. `sched_getaffinity` must return the currently set mask.

---

## PHASE 4.3 — Internal Architecture

### 4.3.1 — The Emulation Strategy Decision: Per-FD State
The most important architectural decision in `libqnxcompat` is how to manage the state needed by emulated file descriptors. Linux `epoll`, `eventfd`, and `timerfd` all create "file descriptors" that behave like real POSIX file descriptors — they can be passed to `select`/`poll`, they can be `read()` and `write()`, they can be `close()`d. But on QNX, the backing objects are not file descriptors.

The solution is a **per-FD state table**: a global data structure that maps real POSIX file descriptors (integers) to `libqnxcompat` state objects. When `epoll_create1()` is called, the library creates a real file descriptor (backed by a pipe or a temporary file) to use as the handle, then stores all the epoll state in the table keyed by that fd. When `epoll_wait()` is called with that fd, the library looks up the state in the table and runs the emulated wait logic.

This approach gives full POSIX file descriptor semantics: the returned fd is a real integer that can be stored in an `int`, passed to other functions, and closed with `close()`. It is fully compatible with code that treats the epoll fd as an opaque integer handle.

### 4.3.2 — The FD State Table Design
The global per-FD state table must be:
- **Thread-safe** — multiple threads may create, use, and close emulated fds simultaneously
- **Fast for lookup** — `epoll_wait` calls the table on every iteration; lookup must be O(1) or very close to it
- **Sparse-array friendly** — file descriptor numbers can be large (up to `OPEN_MAX`); the table should not allocate memory proportional to `OPEN_MAX`
- **Leak-safe** — if a process closes an emulated fd with `close()` instead of the specific destroy function, the library must clean up the state (this requires intercepting `close()` via a wrapper or using a finalizer approach)

**Implementation approach:** A hash map keyed by fd integer, protected by a reader-writer lock. Read operations (lookup during `epoll_wait`, `timerfd_gettime`, etc.) use a read lock and can proceed concurrently. Write operations (create, modify, delete entries) use a write lock. The hash map uses open addressing (not chaining) to avoid dynamic allocation in the hot path.

### 4.3.3 — The `close()` Interception Problem
When code calls `close(epoll_fd)` on an emulated fd, the standard `close()` syscall will close the backing POSIX fd, but it will not clean up the `libqnxcompat` state in the hash map. This creates a state leak.

**The solution:** Wrap `close()` using a function interposer. The library provides its own `close()` function that:
1. Checks if the fd is in the libqnxcompat state table
2. If yes: runs the cleanup logic for that fd type (stop timers, free epoll interest list, etc.), remove from table, then call the real `close()`
3. If no: call the real `close()` directly

This interposer is only active when the application links against `libqnxcompat` — it does not affect other processes.

**The weak symbol approach:** To avoid conflicts with the system `close()`, the wrapper is provided as a weak symbol. If the application provides its own `close()` wrapper (some projects do), the application's version takes precedence and must call `libqnxcompat_close_internal()` explicitly. This edge case is documented.

### 4.3.4 — Memory Management Policy
To keep the library suitable for resource-constrained QNX targets:
- All allocation happens at creation time (`epoll_create1`, `eventfd`, `timerfd_create`, `memfd_create`) — not during operation
- Pre-allocated capacity: epoll interest list starts with capacity for 64 file descriptors (covers most real use cases without reallocation)
- Reallocation policy: double the capacity when the interest list is full (amortized O(1) insertions)
- Freed at destruction time (`close()` on the emulated fd)
- No allocation in `epoll_wait`, `epoll_ctl` for modify/delete operations, `read()` on eventfd or timerfd

---

## PHASE 4.4 — Module 1: epoll Emulation

### 4.4.1 — The Core Problem
`epoll` is Linux's scalable I/O event notification facility. It allows monitoring many file descriptors for readability, writability, and error conditions with a single call. QNX does not have `epoll`. QNX has `select()` and `poll()` (POSIX standard) and its own `ionotify` mechanism. The emulation must implement `epoll` semantics using QNX's available primitives.

### 4.4.2 — The Three epoll APIs to Emulate
- `epoll_create1(flags)` — creates an epoll instance, returns a file descriptor
- `epoll_ctl(epfd, op, fd, event)` — adds, modifies, or removes a file descriptor from an epoll instance
- `epoll_wait(epfd, events, maxevents, timeout)` — waits for events on monitored file descriptors, returns the list of ready fds

### 4.4.3 — The Interest List Data Structure
The core of the epoll implementation is the **interest list**: the set of file descriptors being monitored and what events they are being monitored for. The interest list entry for each monitored fd contains:
- The file descriptor number
- The event mask: which events to watch (`EPOLLIN`, `EPOLLOUT`, `EPOLLERR`, `EPOLLHUP`, `EPOLLET`, `EPOLLONESHOT`)
- The user data: an opaque 64-bit value that is returned with the event (this is how the caller identifies which fd fired)
- Edge-triggered vs level-triggered mode flag
- For edge-triggered mode: a "last seen state" record so the emulation can detect state changes
- One-shot fired flag: for `EPOLLONESHOT`, whether the event has fired since the last arm

The interest list is stored as a dynamic array protected by a mutex. The array is associated with the epoll fd via the per-FD state table.

### 4.4.4 — `epoll_wait` Implementation Algorithm
This is the most complex function in the entire library. The algorithm:

**Phase 1 — Argument Validation:**
1. Validate `epfd` is a known libqnxcompat epoll fd (table lookup)
2. Validate `maxevents > 0`
3. Validate `events` pointer is non-null
4. If any validation fails: set `errno = EINVAL`, return -1

**Phase 2 — Build the poll array:**
1. Acquire a read lock on the interest list
2. For each entry in the interest list, create a `struct pollfd` entry:
   - `fd` = the monitored file descriptor
   - `events` = translated from epoll event flags to poll event flags: `EPOLLIN` → `POLLIN`, `EPOLLOUT` → `POLLOUT`, `EPOLLERR` → `POLLERR`, `EPOLLHUP` → `POLLHUP`
3. Build a `pollfd` array from all interest list entries
4. Release the read lock

**Phase 3 — Call `poll()`:**
1. Call `poll(pollfd_array, nfds, timeout_ms)` with the constructed array
2. `poll()` is the POSIX standard and is available on QNX
3. If `poll()` returns -1 (interrupted by signal): propagate `errno`, return -1
4. If `poll()` returns 0 (timeout): return 0
5. If `poll()` returns positive: proceed to Phase 4

**Phase 4 — Collect ready events:**
1. Acquire a read lock on the interest list
2. Iterate through the pollfd array; for each entry with `revents != 0`:
   a. Find the corresponding interest list entry (by fd number)
   b. Translate `revents` back from poll flags to epoll flags
   c. Apply edge-triggered filtering (see Section 4.4.5)
   d. Apply one-shot logic (see Section 4.4.6)
   e. If the event passes all filters: add to the output `events` array
   f. Stop when `maxevents` is reached
3. Release the read lock
4. Return the count of events added to the output array

**Phase 5 — Handle one-shot disarmament:**
1. For every one-shot fd that fired: acquire write lock, mark it as fired (disarmed), release write lock
2. These disarmed entries remain in the interest list but will not fire again until re-armed with `epoll_ctl(EPOLL_CTL_MOD)`

### 4.4.5 — Edge-Triggered Mode Implementation
Edge-triggered mode (`EPOLLET`) is the most subtle aspect of epoll emulation. In level-triggered mode (the default), `epoll_wait` returns a fd as ready whenever it is in the ready state. In edge-triggered mode, `epoll_wait` only returns a fd when it **transitions** from not-ready to ready.

The emulation tracks transitions for edge-triggered fds:

**Last-seen state tracking:** For each edge-triggered fd in the interest list, store the readiness state as of the last `epoll_wait` call.

**Transition detection algorithm:**
1. After `poll()` returns, for each ET-mode fd:
   a. Determine current state (is it readable/writable right now?)
   b. Compare to last-seen state
   c. If transitioned from not-ready → ready: include in output, update last-seen to ready
   d. If still ready (no transition): do NOT include in output
   e. If transitioned from ready → not-ready: update last-seen to not-ready, do not include in output

**Known limitation:** Perfect edge-triggered emulation using `poll()` is not possible because `poll()` is level-triggered at its core. The emulation provides best-effort ET behavior that covers the common usage patterns. Edge cases where data arrives between the poll return and the state check may cause missed edges. This limitation is documented.

### 4.4.6 — One-Shot Mode Implementation
`EPOLLONESHOT` causes an fd to be automatically disarmed after firing once. The implementation:

1. When an `EPOLLONESHOT` fd fires in `epoll_wait`, mark it as "disarmed" in the interest list
2. On subsequent `epoll_wait` calls, disarmed entries are excluded from the poll array (they don't generate events)
3. To re-arm: the caller must call `epoll_ctl(epfd, EPOLL_CTL_MOD, fd, &new_event)` to re-arm the fd
4. The re-arm operation clears the disarmed flag and updates the event mask

### 4.4.7 — `epoll_ctl` Implementation Algorithm

**EPOLL_CTL_ADD:**
1. Validate the fd is not already in the interest list (if it is: `errno = EEXIST`, return -1)
2. Validate the fd is a valid open file descriptor (attempt `fcntl(fd, F_GETFD)`)
3. Add a new interest list entry with the provided event mask and user data
4. If the interest list is at capacity: resize it (double the capacity)

**EPOLL_CTL_MOD:**
1. Find the interest list entry for the fd (if not found: `errno = ENOENT`, return -1)
2. Update the event mask and user data in the existing entry
3. Clear the edge-triggered last-seen state so the fd is treated as freshly armed

**EPOLL_CTL_DEL:**
1. Find the interest list entry for the fd (if not found: `errno = ENOENT`, return -1)
2. Remove the entry from the interest list (compact the array to avoid gaps)

### 4.4.8 — `epoll_create1` and Teardown

**`epoll_create1(flags)`:**
1. Create a real file descriptor using a QNX mechanism that returns a valid fd integer (a pipe or a temporary file opened in a way that doesn't consume I/O resources — just used as a handle)
2. Allocate the epoll state: interest list (initial capacity 64), edge-triggered state map, mutex, edge-triggered rwlock
3. Register in the per-FD state table: `table[fd] = epoll_state`
4. If `EPOLL_CLOEXEC` flag is set: set `FD_CLOEXEC` on the backing fd
5. Return the fd

**Teardown (via close interposer):**
1. Acquire write lock on the interest list
2. Free the edge-triggered state map
3. Free the interest list array
4. Free the mutex and rwlock
5. Remove from the per-FD state table
6. Call the real `close()` on the backing fd

---

## PHASE 4.5 — Module 2: eventfd Emulation

### 4.5.1 — What eventfd Is
`eventfd` creates a file descriptor for event notification. It maintains a 64-bit unsigned integer counter. Writing to the fd adds to the counter. Reading from the fd returns the counter value and resets it to zero (or decrements by 1 in semaphore mode). The fd becomes readable when the counter is non-zero. It is used as a lightweight signaling mechanism between threads and between the kernel and userspace.

### 4.5.2 — Why Pipes Are the Right Backing Primitive
QNX has `pipe()` which creates a unidirectional byte stream with POSIX read/write semantics. A pipe fd becomes readable when there is data available. By using a pipe as the backing primitive:
- The eventfd fd is a real, pollable POSIX fd
- It works with `poll()`, `select()`, and the emulated `epoll`
- No special multiplexing needed

### 4.5.3 — Counter Semantics Implementation

**The fundamental challenge:** An `eventfd` maintains a single 64-bit counter. A `pipe` moves arbitrary byte streams. The emulation must implement counter semantics on top of a byte stream.

**The encoding scheme:** Every `write()` to an eventfd adds value V to the counter. The emulation writes V as 8 bytes (a 64-bit little-endian integer) into the write end of the pipe. Every `read()` from an eventfd reads all pending data from the pipe, sums all the 8-byte values, and returns the sum. This correctly implements the accumulation semantics.

**Atomicity:** Linux `eventfd` guarantees that a single `write()` is atomic (the counter increment is indivisible). The pipe-based emulation inherits pipe write atomicity: writes of ≤ `PIPE_BUF` bytes are atomic on POSIX systems. Since each write is exactly 8 bytes and `PIPE_BUF` is at least 512 bytes on QNX, this guarantee holds.

### 4.5.4 — Semaphore Mode
In semaphore mode (`EFD_SEMAPHORE`), `read()` returns 1 and decrements the counter by 1 (instead of returning the full counter and resetting to zero). This turns the eventfd into a counting semaphore where each `write(1)` does a V operation and each `read()` does a P operation.

**Semaphore mode implementation:**
- Maintain an explicit counter in the per-FD state (not just rely on pipe byte count)
- `write()`: add value to counter, write 8 bytes to pipe write end (once per write, not per unit)
- `read()`: read 8 bytes from pipe read end; return 1; decrement counter; if counter > 0, write 8 bytes back to pipe write end (to keep the fd readable for the next semaphore decrement)
- This correctly implements the semaphore one-at-a-time dequeue semantics

### 4.5.5 — Non-Blocking Mode
When `EFD_NONBLOCK` is specified:
- If `write()` would overflow the counter (`UINT64_MAX - 1` maximum): return `EAGAIN` instead of blocking
- If `read()` is called when counter is zero (pipe is empty): return `EAGAIN` instead of blocking
- Implemented by setting `O_NONBLOCK` on both ends of the backing pipe

### 4.5.6 — Counter Overflow Handling
Linux `eventfd` documents that writing a value that would cause the counter to exceed `UINT64_MAX - 1` either blocks (blocking mode) or returns `EAGAIN` (non-blocking mode).

**Overflow detection algorithm:**
1. Before writing, read the current counter value from the per-FD state
2. Check if `current_counter + write_value > UINT64_MAX - 1`
3. If overflow would occur:
   - Non-blocking: set `errno = EAGAIN`, return -1
   - Blocking: block until the counter has been reduced enough by a reader (using a condition variable tied to the per-FD state mutex)

### 4.5.7 — `eventfd` Teardown
The per-FD state stores both ends of the pipe. Teardown:
1. Close the read end of the pipe
2. Close the write end of the pipe
3. Free the per-FD state (counter, semaphore flag, mutex, condition variable if blocking overflow support is included)
4. Remove from the state table

---

## PHASE 4.6 — Module 3: timerfd Emulation

### 4.6.1 — What timerfd Is
`timerfd` creates a file descriptor that becomes readable when a timer expires. It is the standard way to integrate timers with event loops on Linux — a single `epoll_wait` call can monitor both I/O events and timer expiration on the same thread. `read()` on the timerfd returns the number of expirations since the last read.

### 4.6.2 — QNX Timer Architecture
QNX has a rich native timer system based on POSIX `timer_create()`. QNX timers can deliver expiration notifications via:
- **Signal** — sends a signal to the process
- **Pulse** — sends a pulse to a QNX channel
- **Thread** — calls a thread function in the process

For `timerfd` emulation, **pulse delivery** is used because pulses can be received on a channel and the channel fd can be monitored for readability. This maps precisely to the timerfd semantics.

### 4.6.3 — The timerfd Backing Architecture
Each `timerfd` instance is backed by:
- A QNX `timer_create()` timer, configured to deliver pulses
- A QNX channel (`ChannelCreate()`) to receive the pulses
- A connection (`ConnectAttach()`) from the channel to the process
- A pipe, where the write end is written to when a pulse arrives, making the read end readable
- A dedicated thread that blocks on the channel receiving pulses and writing to the pipe

The user-facing file descriptor is the **read end of the pipe**. This is a real, pollable POSIX fd that becomes readable when the timer fires. The dedicated thread is the bridge between the QNX pulse system and the POSIX fd world.

### 4.6.4 — The Expiration Count Thread Algorithm
The dedicated per-timerfd thread:

**Main loop:**
1. Block on `MsgReceivePulse()` waiting for a pulse from the timer
2. When a pulse arrives: increment the internal expiration counter (atomically)
3. If the pipe's write buffer has room: write 8 bytes (the current expiration count as a 64-bit integer) to the pipe write end
4. This makes the pipe's read end readable (the timerfd becomes readable)
5. Go back to step 1

**Why write the count:** When the user calls `read()` on the timerfd fd, they read 8 bytes and get the number of expirations since the last read. By writing the cumulative count each time the timer fires (not just a single notification), the read end accurately reflects the total expiration count.

**Coalescing multiple expirations:** If the timer fires multiple times before the user reads the fd, the expirations should coalesce into a single read that returns the total count. The thread handles this by:
- Atomically incrementing the counter on each pulse
- Before writing to the pipe, checking if data is already in the pipe (using `ioctl(FIONREAD)`)
- If data is already there: update the count in place (not trivially doable with pipes — instead, drain the pipe, write the new total)
- This ensures at most one 8-byte chunk is in the pipe at any time, which is the correct timerfd behavior

### 4.6.5 — `timerfd_settime` Implementation Algorithm

**Input processing:**
1. Validate the timerfd fd is in the state table
2. Parse the `itimerspec` struct: `it_value` is the initial expiration time, `it_interval` is the repeat interval
3. If `it_value` is zero: disarm the timer (stop it)
4. Apply the `TFD_TIMER_ABSTIME` flag: if set, the time values are absolute (from the epoch of the specified clock); if not set, they are relative to now

**Timer configuration:**
1. Convert the `itimerspec` to a QNX `itimerspec` (same structure, same semantics — this conversion is trivial)
2. Call `timer_settime()` on the backing QNX timer with the converted times
3. If the timer was previously armed and is being re-armed with a different interval: `timer_settime()` atomically replaces the old configuration
4. If `TFD_TIMER_ABSTIME` is set and the absolute time is in the past: the timer fires immediately (this is correct Linux behavior — do not special-case it)

**Draining on disarm:**
When the timer is disarmed (`it_value = {0,0}`): flush any pending data from the pipe's read buffer and reset the expiration counter to zero. This prevents a stale expiration count from being read after re-arming.

### 4.6.6 — Clock Support

**`CLOCK_REALTIME`:**
- Backed by QNX's `CLOCK_REALTIME` (the wall clock)
- Affected by system time changes (`clock_settime()`)
- Use case: absolute deadlines tied to real-world time

**`CLOCK_MONOTONIC`:**
- Backed by QNX's `CLOCK_MONOTONIC`
- Not affected by system time changes — only moves forward
- Use case: relative timeouts, rate limiting, event loop timeouts
- This is the most common use case in real applications

**Clock conversion:** QNX's clock IDs are identical to POSIX's (same numeric values) so no conversion is needed.

### 4.6.7 — `timerfd_gettime` Implementation
Returns the current timer configuration (time until next expiration and interval):
1. Call `timer_gettime()` on the backing QNX timer
2. Convert the result back to `itimerspec` (trivial, same structure)
3. Return it to the caller

### 4.6.8 — timerfd Teardown
Proper teardown order is critical to avoid use-after-free in the pulse thread:
1. Set a "shutting down" flag visible to the pulse thread
2. Send a special shutdown pulse to the channel (to unblock the thread from `MsgReceivePulse()`)
3. Join the pulse thread (wait for it to exit)
4. `timer_delete()` — stop and destroy the QNX timer
5. `ConnectDetach()` — disconnect from the channel
6. `ChannelDestroy()` — destroy the channel
7. Close both ends of the pipe
8. Free per-FD state

---

## PHASE 4.7 — Module 4: memfd_create Emulation

### 4.7.1 — What memfd_create Is
`memfd_create()` creates an anonymous file that lives in RAM and has no filesystem path. It returns a file descriptor that can be used like a regular file: `ftruncate()` to set size, `mmap()` to get a memory-backed pointer, `read()`/`write()` to manipulate content. The key property is **anonymity** — the file has no filesystem path and is automatically destroyed when all file descriptors referencing it are closed.

### 4.7.2 — QNX Shared Memory as the Backing Primitive
QNX has POSIX shared memory (`shm_open()`, `ftruncate()`, `mmap()`, `shm_unlink()`). The key difference: POSIX shared memory requires a name in the shared memory namespace (`/dev/shmem/name` on QNX). `memfd_create()` requires no name.

**The emulation strategy:** Create a named POSIX shared memory object, immediately `shm_unlink()` it (remove the name), and return the still-open file descriptor. After `shm_unlink()`, the shared memory object has no name but remains accessible via the fd. It will be automatically destroyed when the fd is closed.

**This is semantically identical to `memfd_create()`:** the memory exists, can be sized with `ftruncate()`, can be mapped with `mmap()`, and disappears when all fds are closed.

### 4.7.3 — Name Generation for the Temporary shm Object
Since `shm_open()` requires a name but `memfd_create()` doesn't, the emulation must generate a unique temporary name:

**Algorithm:**
1. Generate a name using the pattern: `/qnxcompat-memfd-<pid>-<counter>` where `pid` is the current process ID and `counter` is a per-process atomic counter
2. This guarantees uniqueness within a process and reasonable uniqueness across processes
3. The name is used only for the `shm_open()` call and immediately removed with `shm_unlink()` on the next line
4. The race window between `shm_open()` and `shm_unlink()` is intentionally minimized — no other operation happens between them

### 4.7.4 — The Complete `memfd_create` Algorithm
1. Generate a unique name (see Section 4.7.3)
2. `shm_open(name, O_RDWR | O_CREAT | O_EXCL, 0600)` — create with exclusive access, readable and writable, owner-only permissions
3. If `shm_open()` fails with `EEXIST`: the counter collision guard fires (should never happen in practice, but retry with an incremented counter)
4. Immediately `shm_unlink(name)` — remove the name from the namespace
5. If `MFD_CLOEXEC` was specified: `fcntl(fd, F_SETFD, FD_CLOEXEC)` on the returned fd
6. Register the fd in the per-FD state table (minimal state: just marks it as a memfd so the close interposer knows it doesn't need special cleanup)
7. Return the fd

### 4.7.5 — What Works Automatically Without Special Emulation
Because the backing fd is a real POSIX shared memory fd:
- `ftruncate(memfd, size)` — works natively, sets the memory size
- `mmap(NULL, size, PROT_READ|PROT_WRITE, MAP_SHARED, memfd, 0)` — works natively
- `read(memfd, buf, count)` and `write(memfd, buf, count)` — work natively
- `lseek(memfd, offset, SEEK_SET)` — works natively
- `fstat(memfd, &st)` — works natively, returns file size etc.
- Passing memfd to another process via `dup()` or via IPC fd passing — works natively

This is the beauty of this emulation approach: by choosing the right QNX primitive, most of the work is done for free.

### 4.7.6 — `MFD_ALLOW_SEALING` Note
Linux's `MFD_ALLOW_SEALING` allows the memfd to be sealed against future modifications (using `fcntl(F_ADD_SEALS)`). This is a Linux-specific feature with no QNX equivalent. The emulation:
- Accepts the `MFD_ALLOW_SEALING` flag without error (to avoid breaking code that always passes it)
- Does NOT enforce the sealing semantics
- Documents this as a known behavioral difference
- Applications that rely on sealing for security must use an alternative approach

---

## PHASE 4.8 — Module 5: Miscellaneous API Emulation

### 4.8.1 — `getrandom` Emulation

**What it does:** Returns cryptographically random bytes, sourced from the OS's entropy pool, without requiring the caller to open `/dev/urandom` themselves.

**QNX backing primitive:** `/dev/urandom` — a character device that provides cryptographically random bytes, available on QNX.

**Algorithm:**
1. Open `/dev/urandom` on first call (lazy initialization, then keep the fd cached for subsequent calls — opening files is expensive on embedded systems)
2. `read(urandom_fd, buf, buflen)` to fill the buffer
3. Handle short reads: `read()` from `/dev/urandom` may return fewer bytes than requested; loop until the full requested count is read
4. `GRND_NONBLOCK` flag handling: if set, return `EAGAIN` if the entropy pool is not yet seeded. On QNX, `/dev/urandom` never blocks but may return low-quality randomness during boot. If `GRND_NONBLOCK` is set, check if the system has collected sufficient entropy before reading (via a QNX-specific entropy readiness check). If not ready: return `EAGAIN`.
5. Thread safety: the cached fd is shared across threads; protect with a mutex on first initialization only (after that, reads from `/dev/urandom` are thread-safe by POSIX)

**Security note documented:** The emulation uses `/dev/urandom` (not `/dev/random`). This is equivalent to `getrandom()` with the `GRND_RANDOM` flag NOT set. For cryptographic use cases on QNX, this is appropriate — QNX's `/dev/urandom` is seeded from hardware entropy sources.

### 4.8.2 — `accept4` Emulation

**What it does:** `accept4(sockfd, addr, addrlen, flags)` is like `accept()` but atomically sets `SOCK_NONBLOCK` and/or `SOCK_CLOEXEC` on the new socket.

**Why atomicity matters on Linux:** On Linux, without `accept4()`, the sequence is `accept()` then `fcntl(fd, F_SETFL, O_NONBLOCK)` — but between these two calls, another thread could `fork()`, and the child would inherit the non-close-on-exec fd. `accept4` closes this race window.

**QNX emulation:**
1. Call `accept(sockfd, addr, addrlen)` normally
2. If `accept()` fails: return -1 with `errno` as set by `accept()`
3. If `SOCK_NONBLOCK` is in flags: `fcntl(newfd, F_SETFL, fcntl(newfd, F_GETFL) | O_NONBLOCK)`
4. If `SOCK_CLOEXEC` is in flags: `fcntl(newfd, F_SETFD, fcntl(newfd, F_GETFD) | FD_CLOEXEC)`
5. Return the new fd

**Known behavioral difference:** The two `fcntl` calls are not atomic. The race window documented in the Linux `accept4` rationale exists in this emulation. For single-threaded programs and programs that don't fork between accept and fcntl (the vast majority), this makes no difference. Document the difference clearly.

### 4.8.3 — `pipe2` Emulation

**What it does:** `pipe2(pipefd, flags)` creates a pipe and optionally sets `O_NONBLOCK` and/or `O_CLOEXEC` on both ends atomically.

**QNX emulation:**
1. Call `pipe(pipefd)` normally
2. If `O_NONBLOCK` is in flags: `fcntl` on both `pipefd[0]` and `pipefd[1]` to set `O_NONBLOCK`
3. If `O_CLOEXEC` is in flags: `fcntl` on both ends to set `FD_CLOEXEC`
4. If any `fcntl` fails: close both pipe ends, return -1 with `errno = EINVAL`
5. Return 0 on success

**Same atomicity note as `accept4`:** not atomic, documented.

### 4.8.4 — `MSG_NOSIGNAL` Emulation

**What it does:** `MSG_NOSIGNAL` is a flag for `send()` and `sendmsg()` that prevents `SIGPIPE` from being delivered if the connection is broken. Normally, writing to a broken socket delivers `SIGPIPE`, which terminates the process by default.

**The challenge:** `MSG_NOSIGNAL` is a flag to `send()`. On QNX, `send()` does not support this flag and will return `EINVAL` if it is passed. The emulation must intercept the `send()` call.

**QNX emulation approach — `send()` wrapper:**
1. Wrap `send()` with a function interposer (same mechanism as the `close()` wrapper)
2. If `MSG_NOSIGNAL` is in the flags:
   a. Save the current `SIGPIPE` disposition (`sigaction(SIGPIPE, NULL, &old_action)`)
   b. Set `SIGPIPE` to `SIG_IGN` (ignore)
   c. Call the real `send()` with `MSG_NOSIGNAL` removed from flags
   d. Restore the previous `SIGPIPE` disposition
   e. Return the result
3. If `MSG_NOSIGNAL` is NOT in the flags: call the real `send()` directly (no overhead)

**Thread safety of the signal manipulation:**
Temporarily ignoring `SIGPIPE` affects all threads. The sequence save→ignore→send→restore is not atomic across threads. If two threads simultaneously send with `MSG_NOSIGNAL`, there is a window where both have saved the same "ignore" disposition and the restore step does the right thing — but the interaction is subtle. The documented approach:
- Use a per-thread `SIGPIPE` block using `pthread_sigmask()` instead of process-wide `signal()`. Block `SIGPIPE` for the calling thread only, make the send call, then unblock. Any `SIGPIPE` generated is swallowed by the blocked mask.
- This is fully thread-safe.

### 4.8.5 — `SOCK_NONBLOCK` and `SOCK_CLOEXEC` in `socket()` Emulation
These are flag values added to the `type` argument of `socket()` on Linux. QNX's `socket()` does not support these flags and will fail or behave incorrectly if they are passed.

**QNX emulation — `socket()` wrapper:**
1. Extract `SOCK_NONBLOCK` and `SOCK_CLOEXEC` bits from the `type` argument
2. Call real `socket()` with only the genuine socket type bits (strip the flag bits)
3. If `SOCK_NONBLOCK` was set: `fcntl()` to set `O_NONBLOCK`
4. If `SOCK_CLOEXEC` was set: `fcntl()` to set `FD_CLOEXEC`
5. Return the socket fd

---

## PHASE 4.9 — Module 6: sched_setaffinity Emulation

### 4.9.1 — What CPU Affinity Is
CPU affinity is the ability to restrict a thread or process to run only on specific CPU cores. This is used in real-time systems to ensure a time-critical thread is not migrated to a different CPU (which can cause cache invalidation, interrupt latency, etc.). QNX supports CPU affinity via its `ThreadCtl()` mechanism, but the API is completely different from Linux's `sched_setaffinity()`.

### 4.9.2 — Linux API
```
sched_setaffinity(pid, cpusetsize, mask)  — set affinity
sched_getaffinity(pid, cpusetsize, mask)  — get affinity
```
The `mask` is a `cpu_set_t` — a bitfield where bit N being set means the thread may run on CPU N.

### 4.9.3 — QNX Equivalent: `ThreadCtl()`
```
ThreadCtl(_NTO_TCTL_RUNMASK, &runmask)   — set affinity for current thread
ThreadCtl(_NTO_TCTL_RUNMASK_GET, &mask)  — get affinity for current thread
```
The `runmask` is a `unsigned` integer bitfield where bit N being set means the thread may run on CPU N — semantically identical to Linux's `cpu_set_t` for systems with ≤ 32 CPUs.

For systems with more than 32 CPUs (rare in embedded QNX deployments):
```
ThreadCtl(_NTO_TCTL_RUNMASK_GET_AND_SET_INHERIT, &runmask_struct)
```
Where `runmask_struct` contains both the current CPU mask and the inheritable mask.

### 4.9.4 — The pid→tid Mapping Problem
Linux's `sched_setaffinity` takes a `pid` (process or thread ID). On Linux, threads have their own `pid`-like identifiers in the `pid` namespace. QNX uses a different model: `ThreadCtl()` operates on the **current thread** only. Setting affinity for another thread (by its ID) requires a different mechanism.

**Emulation decision:** The emulation supports only `pid = 0` (meaning "the calling thread") and `pid = getpid()` (meaning "the main thread of the calling process"). These cover ~95% of real usage patterns. Setting affinity for another thread's Linux TID is not supported — attempting it returns `EPERM` with a documentation note explaining why.

### 4.9.5 — `cpu_set_t` to QNX runmask Conversion Algorithm
Linux's `cpu_set_t` is an array of `unsigned long` values providing up to 1024 CPU bits. QNX's runmask is a single `unsigned int` (32 bits) for the basic case or a larger structure for many-CPU systems.

**Conversion:**
1. Extract bits 0-31 from the `cpu_set_t` using the `CPU_ISSET()` macro
2. Build a `uint32_t` runmask where bit N is set if `CPU_ISSET(N, mask)` is true
3. Warn (at debug log level) if the `cpu_set_t` has any bits set above bit 31 (these cannot be represented in the basic QNX runmask)
4. For the get direction: convert the QNX runmask back to `cpu_set_t` by calling `CPU_ZERO()` then `CPU_SET()` for each set bit

### 4.9.6 — `sched_getaffinity` Algorithm
1. `ThreadCtl(_NTO_TCTL_RUNMASK_GET, &runmask)` to get the current thread's runmask
2. Convert the `uint32_t` runmask to `cpu_set_t` format
3. Store in the user-provided mask pointer
4. Return 0 on success

### 4.9.7 — Validation
Before calling `ThreadCtl()`:
- Validate that `cpusetsize` is at least `sizeof(cpu_set_t)` on Linux (usually 128 bytes) — this guards against misuse
- Validate that `mask` pointer is non-null
- Validate that the requested CPU set only includes CPUs that actually exist on the system (get CPU count from QNX `sysconf(_SC_NPROCESSORS_CONF)`, warn if the mask references non-existent CPUs)

---

## PHASE 4.10 — Public Header Design

### 4.10.1 — Header Architecture Principles
The public headers are the library's contract with its users. They must be:
- **Drop-in compatible with Linux headers** — a project that includes `<sys/epoll.h>` on Linux should be able to include `<qnxcompat/epoll.h>` on QNX and have the same declarations available
- **Self-contained** — each header includes everything it needs; users should not need to include multiple headers in a specific order
- **Guard-safe** — all headers use include guards to prevent double-inclusion
- **Namespace clean** — the library does not pollute the global namespace beyond the specific APIs it emulates

### 4.10.2 — The Master Include Header
One header includes everything: `#include <qnxcompat/qnxcompat.h>`. This is for projects that want to include all emulated APIs at once. Individual module headers are also available for projects that want fine-grained control.

### 4.10.3 — Conditional Compilation Support
A key design feature: the library headers are written so that they can be conditionally included based on the target platform. The pattern:

```
#ifdef __QNX__
#  include <qnxcompat/epoll.h>
#else
#  include <sys/epoll.h>
#endif
```

But even better: the headers detect the platform automatically:

The `<qnxcompat/epoll.h>` header checks if `__QNX__` is defined. If it is NOT defined (i.e., building for Linux), the header simply re-includes the native `<sys/epoll.h>`. This means a project can unconditionally `#include <qnxcompat/epoll.h>` on both Linux and QNX — on Linux it transparently uses the native implementation; on QNX it uses the libqnxcompat emulation.

This "transparent passthrough" design means ported projects can include the libqnxcompat headers everywhere and the same source compiles correctly on both platforms.

### 4.10.4 — Type Compatibility
All types must match their Linux counterparts exactly:
- `struct epoll_event` — identical layout (4 bytes flags + 8 bytes union data)
- `eventfd_t` — `uint64_t` (matches Linux)
- `cpu_set_t` — compatible size and bit layout for ≤ 32 CPUs
- All constant values (`EPOLLIN`, `EPOLLOUT`, `EPOLLET`, `EPOLLONESHOT`, `EFD_NONBLOCK`, `EFD_SEMAPHORE`, `EFD_CLOEXEC`, `TFD_NONBLOCK`, `TFD_CLOEXEC`, `TFD_TIMER_ABSTIME`, `MFD_CLOEXEC`, `GRND_NONBLOCK`) — same numeric values as Linux

### 4.10.5 — Documentation in Headers
Every public function declaration has a documentation comment in the header:
- One-line description of what the function does
- Parameters: what each parameter means
- Return value: what is returned on success and on failure, what `errno` is set to
- Known behavioral differences from Linux
- Example usage (1-3 lines)

This inline documentation is the primary user documentation for the library. It is what developers will read in their editor when they hover over a function call.

---

## PHASE 4.11 — Build System Design

### 4.11.1 — The Build System Challenge
`libqnxcompat` must be compiled with `qcc` targeting QNX 8.0 — it cannot be compiled with the host GCC because it uses QNX-specific APIs (`ChannelCreate`, `MsgReceivePulse`, `ThreadCtl`, `timer_create` with pulse delivery, etc.). This means:
- The library cannot be built in the main GitHub Actions CI pipeline (which runs on Linux without QNX SDP)
- It must be built separately, by the developer, on a machine with QNX SDP 8.0 installed
- The build system must be clear and simple so the developer can build it with a single command

### 4.11.2 — Build System Choice: Make
A standalone `Makefile` for the library. Reasons:
- No CMake needed — the library itself is simple (a set of C source files compiled into a library)
- Developers building QNX libraries are already familiar with make and qcc-based Makefiles
- The scaffold template for `port` already teaches qcc-based Makefiles — consistency
- Simpler than CMake for a library with no subdirectories and no complex dependency detection

### 4.11.3 — Build Targets
The Makefile provides these targets:

**`make all` (default):**
- Compiles all C source files for both architectures (`x86_64` and `aarch64le`)
- Produces both a static library (`libqnxcompat.a`) and a shared library (`libqnxcompat.so`) for each architecture
- Output in architecture-specific subdirectories: `build/x86_64/` and `build/aarch64le/`

**`make static`:**
- Builds only the static libraries
- Useful for environments where only static linking is desired (common in deeply embedded targets)

**`make shared`:**
- Builds only the shared libraries

**`make install DESTDIR=<path>`:**
- Copies headers to `<path>/include/qnxcompat/`
- Copies static and shared libraries to `<path>/lib/`
- Useful for integrating libqnxcompat into a larger project's sysroot

**`make clean`:**
- Removes all build artifacts

**`make test`:**
- Compiles and runs the test suite (see Section 4.12)

### 4.11.4 — Compiler Flags
Flags used when compiling the library with `qcc`:
- **Target flag:** `-Vgcc_ntox86_64` or `-Vgcc_ntoaarch64le` depending on target
- **Optimization:** `-O2` for the production build (balances code size and speed for embedded)
- **Warnings:** `-Wall -Wextra -Wno-unused-parameter` (strict warnings, suppress the one that fires on deliberate unused params in handler functions)
- **C standard:** `-std=c11` (required for `_Static_assert`, `_Atomic`, and other C11 features used internally)
- **QNX source:** `-D_QNX_SOURCE` (enables QNX-specific API declarations)
- **Position independent code:** `-fPIC` for shared library builds
- **Debug symbols:** `-g` in debug builds, stripped in release builds

### 4.11.5 — Static vs Shared Library: When to Use Which
Document the trade-offs for QNX users:

**Static library advantages:**
- Single binary deployment — the library code is embedded in the application binary; no need to deploy a separate `.so` file to the target
- Faster startup — no dynamic linker overhead
- No version conflicts — the application always uses the exact version it was compiled with
- Best choice for: deeply embedded targets, single-application systems, production deployments

**Shared library advantages:**
- Smaller per-process memory footprint if multiple processes use it (shared code pages)
- Can be updated without recompiling applications
- Best choice for: development systems where multiple applications are being tested, systems where multiple ported applications are deployed

---

## PHASE 4.12 — Testing Strategy

### 4.12.1 — Testing Philosophy for libqnxcompat
Testing this library is fundamentally different from testing the Rust parts of QNX Foundry. The tests must run **on QNX 8.0** (not on the Linux host) because they test QNX-specific behavior. The testing strategy:
- Tests are written in C (the same language as the library)
- Tests run on a QNX 8.0 instance (QEMU or real hardware)
- Tests are compiled with `qcc` and deployed to QNX via `foundry qemu deploy`
- Tests produce TAP (Test Anything Protocol) output — a simple line-by-line pass/fail format that any CI tool can parse

### 4.12.2 — Test Structure
Each emulated API has a dedicated test program. Each test program:
- Tests the happy path (the API works correctly with valid inputs)
- Tests error handling (the API returns the correct error for invalid inputs)
- Tests edge cases (overflow, zero values, maximum values)
- Tests thread safety (concurrent access from multiple threads)

### 4.12.3 — epoll Test Cases
- Create an epoll instance, add a readable pipe end, write to the pipe, verify `epoll_wait` returns the pipe as readable
- Test `EPOLLOUT` — verify a writable fd is reported as writable
- Test `EPOLLERR` — verify an error condition on a socket is reported
- Test `EPOLLET` — verify edge-triggered mode only fires on transitions
- Test `EPOLLONESHOT` — verify the fd does not fire a second time after firing once
- Test `epoll_ctl(EPOLL_CTL_MOD)` — verify re-arming a one-shot fd works
- Test `epoll_ctl(EPOLL_CTL_DEL)` — verify removed fds are no longer reported
- Test `maxevents` limiting — verify at most `maxevents` events are returned even if more are ready
- Test `epoll_wait` timeout — verify 0 timeout is non-blocking, -1 timeout blocks, positive timeout times out correctly
- Test concurrent `epoll_wait` from two threads on the same epoll fd
- Test adding 100 fds (more than the initial capacity) to verify resize logic

### 4.12.4 — eventfd Test Cases
- Counter mode: write value, read value, verify returned value equals written value
- Counter accumulation: write 3 times without reading, verify read returns sum
- Semaphore mode: write 3, read 3 times, verify each read returns 1
- Overflow behavior: attempt to write `UINT64_MAX`, verify `EAGAIN` in non-blocking mode
- Non-blocking read on empty eventfd: verify `EAGAIN`
- Interoperability with `poll()`: verify eventfd becomes readable after write, unreadable after read
- Interoperability with emulated `epoll`: verify same behavior as with `poll()`

### 4.12.5 — timerfd Test Cases
- One-shot timer: create, set 50ms timer, `read()` after expiration, verify count is 1
- Repeating timer: create, set 10ms interval, wait 50ms, `read()`, verify count is ~5
- `timerfd_gettime()`: set a timer, immediately get time, verify remaining time is close to set value
- `CLOCK_REALTIME` vs `CLOCK_MONOTONIC`: both should fire correctly
- `TFD_TIMER_ABSTIME`: set an absolute time 100ms in the future, verify fires at the right time
- Disarm: set a timer, disarm it before it fires, verify it does not fire
- Re-arm: set a timer, let it fire, re-arm with new interval, verify new interval is used
- Interoperability with `poll()` and emulated `epoll()`
- Multiple simultaneous timerfds: verify 5 independent timerfds all fire independently

### 4.12.6 — memfd_create Test Cases
- Create memfd, `ftruncate` to 1MB, `mmap`, write pattern, re-read pattern, verify data integrity
- Create memfd, `ftruncate`, `mmap` from two different `mmap()` calls, verify same backing memory
- `fstat()` on memfd: verify `st_size` reflects the `ftruncate` size
- `close()` and re-open: verify there is no way to re-open a closed memfd (it is truly anonymous)
- Multiple memfds: create 10 simultaneously, verify they are independent
- `MFD_CLOEXEC`: verify `FD_CLOEXEC` flag is set on the returned fd

### 4.12.7 — getrandom Test Cases
- Read 32 bytes, verify they are not all zero
- Read 1MB total (in multiple calls), verify statistical randomness (chi-square test on byte distribution)
- `GRND_NONBLOCK`: verify it returns data or `EAGAIN` (not blocks)
- Multiple concurrent `getrandom()` calls from 4 threads, verify no crashes

### 4.12.8 — accept4 and pipe2 Test Cases
- `accept4` with `SOCK_NONBLOCK`: verify the returned socket is non-blocking
- `accept4` with `SOCK_CLOEXEC`: verify `FD_CLOEXEC` is set on the returned socket
- `pipe2` with `O_NONBLOCK`: verify both ends are non-blocking
- `pipe2` with `O_CLOEXEC`: verify both ends have `FD_CLOEXEC` set

### 4.12.9 — sched_setaffinity Test Cases
- Set affinity to CPU 0 only, verify thread runs on CPU 0 (check with QNX `sched_getaffinity`)
- Get affinity without setting: verify default is "all CPUs"
- Set then get: verify the get returns the value that was set
- Set invalid CPU (beyond system CPU count): verify returns `EINVAL`
- Thread affinity: set affinity in one thread, verify it doesn't affect other threads

---

## PHASE 4.13 — Integration with `foundry port`

### 4.13.1 — How libqnxcompat and foundry port Work Together
`foundry port` has a `--fix-strategy` flag with two options: `patch` (rewrite source) and `shim` (use libqnxcompat). When `shim` mode is selected, the porting pipeline:
1. Adds `libqnxcompat` to the project's build configuration (CMake: `target_link_libraries(... qnxcompat)`, Make: `LDFLAGS += -lqnxcompat`)
2. Adds the libqnxcompat include path to the project's include flags
3. For each error matched by rules 5-9 and 13-16 (the epoll, eventfd, timerfd, memfd, getrandom, accept4, pipe2 rules): instead of patching the source, adds the corresponding `#include <qnxcompat/api.h>` include to the offending file
4. This often resolves an entire class of errors by just adding one or two include lines, without touching the actual call sites

### 4.13.2 — Shim Mode Decision Guide (documented for users)
When should a developer choose shim mode vs patch mode?

**Choose shim mode when:**
- The goal is to maintain a close relationship with upstream (minimal diffs make upstream PRs easier)
- The project uses many of the covered Linux APIs pervasively (would require many source changes in patch mode)
- The target QNX system will always have libqnxcompat available
- Speed of porting is more important than zero runtime dependencies

**Choose patch mode when:**
- The goal is a fully independent port with no library dependencies
- The project is being shipped as a product where controlling all dependencies is important
- The emulated APIs are used in only a few places (fewer changes than you would think)
- Performance is critical and the overhead of emulation is not acceptable

**Use both together:** Some projects benefit from using patch mode for most issues and shim mode for the complex ones (epoll especially). The porter supports mixing: apply shim mode first (gets the project compiling), then optionally apply patch mode to specific files afterward.

---

## PHASE 4.14 — Documentation

### 4.14.1 — The Library README
The `libqnxcompat` directory has its own README that is comprehensive enough for the library to be used as a standalone project (independent of QNX Foundry):

- **What it is** — one paragraph introduction
- **API coverage table** — every emulated API with its coverage level (full/partial) and known differences
- **Quick start** — how to build and link against the library in 5 steps
- **API reference** — brief description of each function (the headers are the full reference)
- **Known behavioral differences** — a consolidated list of all documented differences from Linux behavior
- **Building from source** — the exact make commands
- **Running the tests** — how to deploy and run the test suite on a QNX target
- **Contributing** — how to add emulation for a new API

### 4.14.2 — Known Differences Document
A dedicated "behavioral differences" section documenting every known difference from Linux behavior:
- epoll: `EPOLLEXCLUSIVE` not supported; edge-triggered mode has non-atomic state read (documented race)
- accept4/pipe2: flag application is not atomic (two separate `fcntl` calls)
- MSG_NOSIGNAL: implemented via per-thread signal masking, not per-call
- sched_setaffinity: `pid != 0` and `pid != getpid()` not supported
- memfd_create: `MFD_ALLOW_SEALING` accepted but not enforced

This document is crucial for trust: developers need to know what they are relying on and what limitations to test for.

---

## PHASE 4.15 — Phase 4 Definition of Done

### How to know Phase 4 is complete and you are ready to move to Phase 5:

**Build verification:**
- ✅ `make all` builds both static and shared libraries for x86_64 with zero errors and zero warnings
- ✅ `make all` builds both static and shared libraries for aarch64le with zero errors and zero warnings
- ✅ `make install` installs headers and libraries to a test prefix correctly
- ✅ A simple test program that includes `<qnxcompat/qnxcompat.h>` and links against `libqnxcompat.a` compiles and links without errors

**API correctness (on QNX 8.0 via QEMU):**
- ✅ All epoll test cases pass
- ✅ All eventfd test cases pass
- ✅ All timerfd test cases pass
- ✅ All memfd_create test cases pass
- ✅ All getrandom test cases pass
- ✅ All accept4 and pipe2 test cases pass
- ✅ All sched_setaffinity test cases pass

**Thread safety:**
- ✅ All thread safety test cases pass (concurrent access from 4 threads with no crashes, deadlocks, or data corruption)

**Integration:**
- ✅ `foundry port` with `--fix-strategy shim` correctly adds libqnxcompat to a test project's build and the project compiles
- ✅ The epoll emulation works with the timerfd emulation (timerfd fd is pollable via emulated epoll)
- ✅ The eventfd emulation works with the epoll emulation (eventfd fd is pollable via emulated epoll)

**Headers:**
- ✅ All headers have correct include guards
- ✅ Linux-passthrough works: including `<qnxcompat/epoll.h>` on a Linux host compiles correctly and uses native epoll
- ✅ All public functions have documentation comments

**Documentation:**
- ✅ Library README is complete with API coverage table, quick start, known differences
- ✅ All known behavioral differences from Linux are documented

> **Once all checks above are green, Phase 4 is done. The compatibility library is a standalone, tested, documented deliverable. Move to Phase 5 — `foundry port`, the star feature.**