# Porting {{ project_name }} to QNX 8.0

Author: {{ author_name }} | Generated: {{ date }} | Foundry {{ foundry_version }}
Upstream: {{ project_name }}{% if source_url %} — {{ source_url }}{% endif %}
Upstream build system:{% if upstream_build_system %} {{ upstream_build_system }}{% else %} not recorded (set it with `--upstream-build-system`) {% endif %}
Target architecture: {{ target_arch }} | QNX SDP: {{ qnx_sdp_version }}

This document is your porting workbook. Tick boxes as you go. Status values: TODO, IN PROGRESS, DONE, N/A.{{ porting_notes_placeholder }}

## Status checklist

Tick each item as you work. Each item says what to look for, where it
usually appears, and the usual fix.

### Build setup

- [ ] TODO — QNX SDP environment sourced (`QNX_HOST`, `QNX_TARGET` set). Look for: `qcc: command not found` at configure time. Where: your shell. Fix: source the SDP environment script (usually `qnxsdp-env.sh`).
- [ ] TODO — Toolchain file used for the first configure. Look for: host `gcc` in the configure log. Where: `cmake/` / build log. Fix: pass `-DCMAKE_TOOLCHAIN_FILE=cmake/toolchain-qnx.cmake` (CMake upstreams).
- [ ] TODO — Compiler detection disabled for QNX. Look for: a misleading first-configure failure. Where: CMake cache. Fix: the toolchain file sets `CMAKE_C_COMPILER_FORCED`; keep it.
- [ ] TODO — Host headers/libraries not picked up by `find_*`. Look for: `/usr/include/...` paths in compile lines. Where: build log. Fix: `CMAKE_FIND_ROOT_PATH` modes are `ONLY` for library/include in the toolchain file; do not override them.
- [ ] TODO — Redundant Linux link flags removed. Look for: `cannot find -lpthread` (also `-lrt`, `-ldl`, `-lutil`). Where: link line. Fix: drop them; on QNX those are part of libc.

{% if upstream_build_system == "cmake" %}
### CMake upstream notes

- [ ] TODO — Wrapper `CMakeLists.txt` in place. Look for: upstream options that test the host OS. Where: upstream `CMakeLists.txt`. Fix: keep the wrapper and pass QNX overrides there; do not edit upstream files in place.
- [ ] TODO — Upstream `project(... VERSION ...)` kept. Where: upstream `CMakeLists.txt`. Fix: the wrapper only adds QNX settings around `add_subdirectory(upstream)`.
- [ ] TODO — Feature tests that fail on QNX reviewed one by one. Look for: `CMAKE_SYSTEM_NAME` checks that assume Linux. Fix: add a QNX branch or a cache variable override.
{% elif upstream_build_system == "autotools" %}
### Autotools upstream notes

- [ ] TODO — Cross configure flags set. Look for: configure builds host test programs and runs them. Where: `./configure` log. Fix: use `scripts/configure-qnx.sh` (`--host`, `--build`, `CC=qcc`, `CXX=q++`).
- [ ] TODO — `config.sub`/`config.guess` accept the QNX tuple. Look for: `cannot guess build type`. Fix: update them or pass `--build` explicitly (the script does).
- [ ] TODO — Environment variables exported before configure. Where: `scripts/qnx-env.sh`. Fix: source it in the same shell before `./configure`.
{% elif upstream_build_system == "meson" %}
### Meson upstream notes

- [ ] TODO — Cross file used. Look for: `meson setup` error about native build. Where: `meson setup` log. Fix: pass `--cross-file meson/cross-qnx.ini` (see `scripts/meson-setup-qnx.sh`).
- [ ] TODO — `needs_exe_wrapper` decision recorded. Look for: feature checks that run a built binary on the host. Fix: set `needs_exe_wrapper = false` in the cross file and cross-compile the test, or leave it true only if you can run QNX binaries on the host.
- [ ] TODO — Native compiler paths not used in cross section. Where: `meson/cross-qnx.ini`. Fix: compilers point at `qcc`/`q++` under `$QNX_HOST`.
{% elif upstream_build_system == "make" %}
### Make upstream notes

- [ ] TODO — Variable override file included. Look for: hardcoded `gcc` in compile lines. Where: upstream `Makefile`. Fix: include `make/qnx-vars.mk` before the upstream rules; it sets `CC`, `CXX`, `AR`, `STRIP`.
- [ ] TODO — `CFLAGS`/`LDFLAGS` append, not replace. Look for: `fatal error: ... No such file or directory` for QNX headers. Fix: use `override CFLAGS += ...` in your file so upstream flags survive.
- [ ] TODO — No `$(shell ...)` host probes left. Look for: host paths in `CPPFLAGS`. Fix: guard them with `ifeq ($(OS),QNX)` or the override file.
{% else %}
### Upstream build system not recorded

- [ ] TODO — Record the upstream build system. Fix: re-run the scaffold with `--upstream-build-system cmake|autotools|meson|make`, or edit this file and delete this section.
- [ ] TODO — Build setup checklist above. It applies to every upstream type.
{% endif %}

### Source porting (common Linux → QNX issues)

- [ ] TODO — Missing headers. Look for: `fatal error: sys/epoll.h` and similar. Where: `#include` lines. Fix: QNX ships `epoll` (`-lepoll`) and `eventfd` (`-leventfd`); other Linux-only headers need a shim or a patch. See the API table below.
- [ ] TODO — `pthread`/`rt`/`dl` link flags. Look for: `cannot find -lpthread`. Fix: drop the flags; they are part of libc on QNX.
- [ ] TODO — `timerfd`/`signalfd`/`memfd`/`getrandom` use. Look for: implicit function declaration warnings. Fix: use `libqnxcompat` shims or rewrite to QNX timers/pulses. See the decision guide below.
- [ ] TODO — Endianness and socket options. Look for: wrong values at runtime, not compile time. Fix: test `SO_*` options on QNX; some Linux socket options do not exist yet.
- [ ] TODO — Paths and `/proc` assumptions. Look for: code that reads `/proc/self/...`. Fix: QNX has no `/proc`; use `getpid()`/`argv[0]`-based paths.
- [ ] TODO — `printf` logging lost on target. Look for: no output in the QEMU console. Fix: log with slogger2 (`slog2info`) for service-like programs.

## Known issues

Record each issue you hit here: error pattern, file, fix, status.

- {{ porting_notes_placeholder }}

## Build system notes

{% if upstream_build_system == "cmake" %}
CMake upstream. Build with the wrapper in the project root:

```sh
cmake -S . -B build -DCMAKE_TOOLCHAIN_FILE=cmake/toolchain-qnx.cmake
cmake --build build
```

Keep upstream changes in `upstream/` (your copy of the upstream tree). Put QNX overrides in the wrapper `CMakeLists.txt`, not in upstream files, so rebasing on a new upstream release stays easy.
{% elif upstream_build_system == "autotools" %}
Autotools upstream. Configure for QNX with the generated script:

```sh
source scripts/qnx-env.sh
./scripts/configure-qnx.sh
make -j4
```

`--host`/`--build`/`CC`/`CXX` are set in the script. Override `HOST_TRIPLE` there if your SDP reports a different tuple (`qcc -V`).
{% elif upstream_build_system == "meson" %}
Meson upstream. Set up with the cross file:

```sh
source scripts/qnx-env.sh
./scripts/meson-setup-qnx.sh
meson compile -C build-qnx
```
{% elif upstream_build_system == "make" %}
Make upstream. Include the override file in the upstream `Makefile` (before its rules), or pass it on the command line:

```sh
source scripts/qnx-env.sh
make -f Makefile -f make/qnx-vars.mk
```
{% else %}
No upstream build system was recorded. When you know it, add the matching section here and generate the matching file: CMake wrapper `CMakeLists.txt`, autotools `scripts/configure-qnx.sh` + `scripts/qnx-env.sh`, Meson `meson/cross-qnx.ini`, or Make `make/qnx-vars.mk`.
{% endif %}

## Linux → QNX API replacements (quick reference)

| Linux | QNX 8.0 | Notes |
|---|---|---|
| `epoll_create`/`epoll_wait` | `epoll` in libc (`-lepoll`) | Already shipped; do not rebuild it. |
| `eventfd` | `eventfd` (`-leventfd`) | Already shipped. |
| `pthread_create` (`-lpthread`) | pthreads in libc | Drop `-lpthread`. |
| `clock_gettime`/`timer_create` | libc; pulses to a channel | No `-lrt` needed. |
| `timerfd_*` | `timer_create` + `SIGEV_PULSE`, or `libqnxcompat` | See decision guide below. |
| `signalfd` | signal handlers + a self-pipe/channel, or `libqnxcompat` | Never block signals you still need. |
| `memfd_create` | `shm_open`/`mmap` or `libqnxcompat` | Shared memory semantics differ slightly. |
| `getrandom` | `getrandom` may be absent; read `/dev/urandom` or use `libqnxcompat` | Check the skills list; do not link a random-number library you do not need. |
| `inotify` | ionotify on QNX resmgrs | Not a drop-in replacement; redesign the watch. |
| `dlopen` (`-ldl`) | `dlopen` in libc | Drop `-ldl`. |
| `/proc/self/exe` | `argv[0]` / `getpid()` paths | QNX has no `/proc`. |
| `printf` to a terminal | slogger2 (`slog2info`) | QNX services usually have no terminal. |

## libqnxcompat decision guide

`libqnxcompat` (in the foundry repo, `libqnxcompat/`) covers missing
pieces only; QNX already ships `epoll` and `eventfd`. Use a shim when
the Linux API is a thin wrapper and the behavior matches. Patch the
source directly when the API does not map cleanly (for example
`signalfd` or `inotify`), because a shim then hides a design change
you still have to make.

- Shim: `timerfd` → `timer_create` + pulse, `getrandom` wrapper.
- Patch directly: event-loop redesigns (`epoll` → QNX dispatch), filesystem watches (`inotify` → ionotify).
- Include path: `<libqnxcompat>/include`. Link: build `libqnxcompat.a` with `qcc` and link it explicitly. There is no `-lqnxcompat` in the SDP.

## Testing notes

- Build first with the QNX toolchain; a host build proves nothing.
- Run `./scripts/qemu-build-and-test.sh` to build, boot QEMU, copy the binary in, run it, and report pass/fail.
- Capture QNX output with `slog2info` when the program logs there.
- Record the test result below for each milestone (first build, first run, upstream test suite).

## Upstream PR tracking

| Change | Upstream PR / commit | Status |
|---|---|---|
| _(example)_ QNX build fix | _(none yet)_ | TODO |

{{ porting_notes_placeholder }}
