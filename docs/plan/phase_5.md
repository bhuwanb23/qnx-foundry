# PHASE 5 — `foundry port` (Automated Linux→QNX Porter) ⭐ STAR FEATURE
### Deep Elaboration — All Sub-Phases, Algorithms, Technical Decisions & Everything You Need to Know

---

## PHASE 5.1 — Design Philosophy & Goals

### 5.1.1 — What `foundry port` Is
`foundry port` is an automated pipeline that takes a Linux C/C++ project — given nothing more than a Git URL — and attempts to make it compile, link, and run on QNX 8.0 without manual intervention. It is not a simple script. It is a full intelligent pipeline with multiple stages: detection, configuration, compilation, error analysis, rule matching, AST-level patching, verification, deployment, testing, and report generation. Each stage feeds the next. Each failure is an opportunity for the next iteration to do better.

The analogy is a skilled QNX porter sitting at their desk, working through a project methodically: reading error messages, knowing exactly what each one means, knowing exactly how to fix it, applying fixes systematically, rebuilding, and repeating — except QNX Foundry does this in seconds and documents every decision it makes.

### 5.1.2 — Why This Is the Star Feature
Every other feature in QNX Foundry is valuable, but `foundry port` is the one that justifies the entire platform's existence. The documented reality of the QNX ecosystem is that porting Linux software is the single biggest barrier to QNX adoption. The QNX community has explicitly stated that "open source software for modern QNX releases is essentially non-existent." BlackBerry's stated goal of incorporating QNX variants into popular open-source projects cannot be achieved if porting is a manual, expert-only, days-long process. `foundry port` turns that process into minutes.

### 5.1.3 — The Two Key Technical Differentiators vs All Competitors
Every other porting tool in the hackathon field uses one of two approaches:
1. **Regex-based patching** — find the error string, regex-replace the offending text. This breaks on multi-line constructs, nested macros, preprocessor conditionals, and complex include chains.
2. **Manual checklists** — generate a report of what needs to be fixed, leave the fixing to the developer.

QNX Foundry's `foundry port` uses two approaches that no competitor has:

**Differentiator 1 — AST-Level Patching via tree-sitter:**
tree-sitter builds a full concrete syntax tree of every source file. Patches are applied by locating and modifying AST nodes — not text. This correctly handles every construct that breaks regex-based patching: multi-line macros, nested conditionals, complex include hierarchies, macro-wrapped function calls. The patcher knows the difference between a string literal that happens to contain "epoll" and an actual `#include <sys/epoll.h>` directive.

**Differentiator 2 — libqnxcompat Shim Mode:**
Instead of patching every call site, shim mode satisfies the missing APIs through a compatibility library. This produces ports that maintain a minimal diff from upstream — a critical property for the goal of contributing fixes back to open-source projects.

### 5.1.4 — Design Goals
- **High success rate on common projects** — the 37-rule database must cover the vast majority of issues encountered in real Linux projects (spdlog, nlohmann-json, zlib, curl, libuv, Boost subsets)
- **Transparency** — every decision the pipeline makes is logged: which rule fired, which file was patched, what change was made, why
- **Safety** — the original source is never modified; all changes happen on a git branch, fully reversible
- **Upstream-friendliness** — the output is not just a working QNX port; it is the starting point for an upstream PR
- **Graceful degradation** — if the pipeline cannot achieve a full port, it produces a partial report telling the developer exactly where it got stuck and what manual work remains

### 5.1.5 — What the Pipeline Does NOT Do
- Does not port projects that require Linux kernel interfaces (`/proc`, `/sys`, `netlink`, `eBPF`, `io_uring`)
- Does not port GUI applications (Qt, GTK, etc.) — QNX has Qt support but it requires separate setup
- Does not handle Rust or Go projects — only C and C++ (the languages targeted by qcc)
- Does not handle Python C extensions — these require a Python interpreter port first
- Does not guarantee correctness of ported code at runtime — it guarantees compilation and a basic smoke test; full behavioral testing is the developer's responsibility

---

## PHASE 5.2 — The Pipeline Architecture

### 5.2.1 — The Twelve Pipeline Stages
`foundry port` runs through twelve sequential stages. Each stage either succeeds and passes control to the next stage, or fails and either triggers a retry (for the fix loop stages) or terminates with a partial report:

```
Stage 1:  Input Validation & Pre-flight
Stage 2:  Repository Clone
Stage 3:  Build System Detection
Stage 4:  Toolchain Configuration Generation
Stage 5:  Initial Build Attempt
Stage 6:  Error Parsing & Diagnostic Extraction
Stage 7:  Rule Matching
Stage 8:  Fix Application (AST Patcher)
Stage 9:  Rebuild & Convergence Check   ← iterates back to Stage 6
Stage 10: QEMU Deployment
Stage 11: Smoke Testing
Stage 12: Report & Patch Generation
```

Stages 6 through 9 form the **auto-fix loop** — the core of the porter. This loop runs until one of four exit conditions:
- **Success:** the build produces a binary with zero errors
- **Stall:** the same set of errors appears in two consecutive iterations (the rules are not making progress)
- **Max iterations:** a configurable iteration limit is reached (default: 10)
- **No matching rules:** errors remain but no rule in the database matches them (manual intervention needed)

### 5.2.2 — Pipeline State Object
The entire pipeline operates on a central **port state** object that is passed through every stage and accumulated as the pipeline progresses. This state object contains:
- The repository path on disk
- The detected build system
- The generated toolchain configuration
- The iteration history: for each iteration, the full build result, the list of diagnostics, the list of matched rules, and the list of applied fixes
- The current list of unresolved errors (errors that have not been matched by any rule)
- The fix strategy (patch vs shim)
- Flags: QEMU deployment requested, smoke test requested, report requested
- The final verdict: FULLY PORTED / PARTIALLY PORTED / FAILED

This state object is also the source from which the final report is generated — it contains the complete history of everything the pipeline did.

### 5.2.3 — Iteration Tracking and the Convergence Problem
The auto-fix loop must detect when it is stuck. Without this, it would loop forever applying the same (ineffective) fix and never terminating.

**The convergence check algorithm:**
After each rebuild, compare the current diagnostic set to the previous iteration's diagnostic set:
1. Extract the **error fingerprint** of each diagnostic: a hash of (file path, line number, error message text). Do not include column number (reformatted code may shift columns).
2. Build the set of fingerprints for the current iteration.
3. Compare to the previous iteration's fingerprint set.
4. If the sets are identical (same errors, same locations): declare **stall** — the loop is stuck.
5. If the current set is a strict subset of the previous set (some errors fixed, none added): **good progress** — continue.
6. If the current set contains new fingerprints not in the previous set (the patch introduced new errors): **regression** — this is handled specially (see Section 5.8).
7. If the current set is empty: **success**.

**The max-iterations safety valve:**
Even if progress is being made (errors are decreasing), the loop stops at the configured maximum iteration count. This prevents pathological cases where each iteration fixes one error but introduces two new ones, and the total error count slowly creeps upward.

---

## PHASE 5.3 — Stage 1: Input Validation & Pre-flight

### 5.3.1 — Input Validation
Before doing anything network-related or time-consuming, validate all inputs:

**URL validation:**
- Must be a valid URL (parseable)
- Must use `https://` or `git@` scheme (SSH or HTTPS git protocols)
- Supported hosts: GitHub, GitLab, Bitbucket (these have known URL patterns that allow extracting the repository name and owner)
- The repository name is extracted from the URL and used as the workspace directory name
- If the URL is a GitHub/GitLab/Bitbucket URL, verify it looks like a git repository URL (not a raw file URL or a web page URL)

**Flag validation:**
- `--fix-strategy` must be `patch` or `shim` (not both, not neither — default is `patch`)
- `--max-iterations` must be a positive integer between 1 and 50
- `--arch` must be `x86_64` or `aarch64` — not both simultaneously (porting one arch at a time is the correct workflow)
- If `--no-qemu` is set and `--smoke-test` is also set: conflict — cannot smoke test without QEMU; error with clear message

**Environment pre-flight:**
Run a targeted subset of doctor checks (not the full 39-check suite — just the essential ones for this pipeline):
- Is `qcc` accessible and working? (critical — without this, nothing compiles)
- Is `git` available? (critical — needed for clone and patch generation)
- Is `cmake` available? (recommended — needed if the project uses CMake)
- Is QEMU running (if `--no-qemu` is not set)? (recommended — needed for deployment stage)
- Is sufficient disk space available? (a large project clone + build can easily consume 2-5 GB)

If any critical check fails: print the specific failure and suggest running `foundry doctor` for the full diagnosis. Do not proceed.

### 5.3.2 — Workspace Management
The porter uses a persistent workspace directory for each ported project:
- Location: `~/.local/share/qnx-foundry/workspaces/<repo-name>-<url-hash>/`
- The URL hash distinguishes between two repositories with the same name from different hosts
- If the workspace already exists (the user has run the porter on this project before):
  - Offer three options: **reuse** (continue from where it left off), **fresh** (delete and start over), **abort**
  - Default to asking interactively if in a terminal; default to `fresh` if `--yes` flag is set

### 5.3.3 — The Progress Display Setup
Before the pipeline begins, initialize the live progress display:
- A multi-line display showing the current stage and an overall pipeline progress indicator
- Stage labels: "Cloning", "Detecting Build System", "Configuring Toolchain", "Building", "Analyzing Errors", "Matching Rules", "Applying Fixes", "Rebuilding"... etc.
- Current stage shows a spinner while running, ✅ when complete, ❌ if failed
- An iteration counter shows current/max iterations during the fix loop
- A live error count shows "X errors remaining" during the loop, counting down as fixes are applied
- This display is what the demo video will show — it needs to look impressive and informative simultaneously

---

## PHASE 5.4 — Stage 2: Repository Clone

### 5.4.1 — Clone Strategy Decision
Two clone depth options:

**Shallow clone (default):**
- Clone with depth=1 (only the latest commit, no history)
- Dramatically faster for large repositories (seconds vs minutes for projects like curl or Boost)
- Sufficient for porting work — the porting happens on a new branch on top of the latest commit
- Limitation: cannot do git bisection, cannot access historical versions
- Use this by default

**Full clone (with `--full-clone` flag):**
- Complete repository history
- Needed only if the developer wants to port a specific historical version or needs bisection
- Significantly slower; not needed for the common case

### 5.4.2 — Clone Progress Reporting
Large repositories can take time to clone. The progress display must show meaningful feedback:
- Object count: "Receiving objects: 1,234 / 15,678" (shown as a progress bar)
- Network speed: "2.3 MB/s"
- Size received: "12.4 MB / 54.2 MB"
- Elapsed time

This feedback uses the git2 library's progress callback mechanism — the callback receives clone progress data and updates the display in real time.

### 5.4.3 — Post-Clone Verification
After the clone completes:
1. Verify the repository is not empty (has at least one commit)
2. Verify the working tree is clean (no unexpected files from a botched previous clone)
3. Detect the default branch name: `main`, `master`, `develop`, or whatever the upstream uses (never assume — read the HEAD reference)
4. Record the clone SHA (the exact commit being ported) for the porting report and for the upstream PR description ("This patch was developed against commit `abc1234`")
5. Record the upstream project name and description from the git config (used in the generated PR description)

### 5.4.4 — Creating the Porting Branch
Immediately after clone, before touching any files:
1. Create a new branch named `qnx-port/<YYYY-MM-DD>` from the current HEAD
2. Check out this branch
3. All subsequent file modifications happen on this branch
4. The original default branch remains unmodified and can always be compared against

This is critical for the patch generation stage: the git diff between the porting branch and the original branch is exactly the set of changes needed to port the project.

---

## PHASE 5.5 — Stage 3: Build System Detection

### 5.5.1 — Why Build System Detection Is Non-Trivial
Linux projects use many different build systems, and the same project may have multiple build system files (a CMakeLists.txt AND a Makefile AND an Autotools configure.ac, for example). The detector must determine:
1. Which build system files are present?
2. Which build system should be used for the QNX port?
3. What are the entry points (the top-level files that drive the build)?

### 5.5.2 — Detection Priority Order
When multiple build systems are present, use this priority order (most QNX-friendly first):

**Priority 1: CMake** — if `CMakeLists.txt` exists in the root
CMake is the best choice for QNX porting because:
- CMake has built-in QNX support (since CMake 3.0, with improvements in 3.21+)
- Toolchain files provide clean cross-compilation configuration
- CMake's `find_package` and `find_library` can be redirected to the QNX sysroot

**Priority 2: Meson** — if `meson.build` exists in the root
Meson is a modern build system with cross-compilation support via "cross files"

**Priority 3: Autotools** — if `configure.ac` or `configure.in` exists, or if `configure` exists
Autotools has cross-compilation support via the `--host` flag but requires more careful handling

**Priority 4: Plain Make** — if only a `Makefile` or `GNUmakefile` exists
Most flexible but requires the most invasive toolchain injection

**Priority 5: No build system detected** — single C/C++ files in the root
Handle as a simple `qcc` direct compilation case

### 5.5.3 — Confidence Scoring Algorithm
The detector does not simply check for file existence — it assigns confidence scores:

For each detected build system, compute a confidence score from 0 to 100 based on:
- Presence of the primary file (`CMakeLists.txt` → +40 points)
- Presence of secondary files (`cmake/` directory → +20, `CMakePresets.json` → +10)
- Content analysis of the primary file (does `CMakeLists.txt` actually contain `project()` and `add_executable()` → +30)
- Absence of competing build system files (no `configure.ac` alongside `CMakeLists.txt` → +10)

Report the top-confidence build system as the primary choice and show the confidence score in verbose output. If multiple build systems score above 70%, report all of them and let the user choose (or proceed with the highest score in non-interactive mode).

### 5.5.4 — Nested Build System Detection
Some projects have subdirectories with their own build systems (e.g., a CMake project that includes a vendored Autotools library). The detector:
1. Scans the root and first two levels of subdirectories
2. Notes any nested build systems found (reported in verbose output)
3. Does NOT attempt to automatically handle nested build systems — the top-level build system is authoritative; nested dependencies are handled through CMake's FetchContent or find_package mechanisms

### 5.5.5 — CMakeLists.txt Deep Analysis
For CMake projects, perform deeper analysis of the CMakeLists.txt to understand what will need to be changed:

**Scan for:**
- `cmake_minimum_required(VERSION X.Y)` — if below 3.21, note that QNX support may be incomplete
- `find_package(Threads REQUIRED)` — will need to be removed (QNX has POSIX threads in libc)
- `target_link_libraries(... pthread)` — will need `-lpthread` removed
- `target_link_libraries(... rt)` — will need `-lrt` removed
- `target_link_libraries(... dl)` — will need `-ldl` removed
- `add_compile_definitions(__linux__)` or similar — will need QNX guards
- `if(UNIX)` blocks — may need `OR QNX` added
- `if(LINUX)` blocks — will need explicit `else` or QNX variant
- Hardcoded `/proc/` paths — Linux-specific, will not work on QNX
- `find_library(... NAMES epoll)` — epoll is not a library, this will fail on QNX

This analysis pre-populates the toolchain configuration with known issues and provides the first batch of rules to be matched even before the first compile attempt.

### 5.5.6 — Build System Detection Report
The detection stage produces a brief report (shown in progress output):

```
Build System Detection:
  ✅ CMake detected (confidence: 94%)
     Entry point: CMakeLists.txt
     CMake version requirement: 3.14 (QNX needs 3.21+)
     Detected problematic patterns: -lpthread, -lrt, find_package(Threads)
     Subdirectory dependencies: 3 (handled via CMake FetchContent)
  ℹ️  Makefile also present (confidence: 45%) — will not be used
```

---

## PHASE 5.6 — Stage 4: Toolchain Configuration Generation

### 5.6.1 — The Purpose of Toolchain Configuration
Before the first build attempt, the pipeline must set up the QNX cross-compilation environment for the detected build system. This means creating configuration files that tell the build system:
- Use `qcc` and `q++` instead of the host GCC/Clang
- Use the QNX sysroot (`$QNX_TARGET/<arch>/`) for headers and libraries
- Target the correct QNX architecture
- Apply the correct QNX-specific compiler flags
- Strip Linux-specific flags that qcc does not support

### 5.6.2 — CMake Toolchain File Generation
For CMake projects, generate a complete toolchain file. This is not a template from the scaffold system — it is dynamically generated based on:
- The detected CMake minimum version (may need to be bumped to 3.21)
- The target architecture from configuration
- Paths from the current QNX SDP installation
- Pre-emptive fixes for patterns detected in the CMakeLists.txt analysis

**What the generated toolchain file contains:**
- `CMAKE_SYSTEM_NAME` set to `QNX`
- `CMAKE_SYSTEM_PROCESSOR` set to target arch
- `CMAKE_C_COMPILER` pointing to `qcc`
- `CMAKE_CXX_COMPILER` pointing to `q++`
- `CMAKE_SYSROOT` pointing to `$QNX_TARGET/<arch>/`
- `CMAKE_FIND_ROOT_PATH` pointing to the QNX sysroot
- `CMAKE_FIND_ROOT_PATH_MODE_PROGRAM` set to `NEVER` (don't look in sysroot for host programs like cmake, python)
- `CMAKE_FIND_ROOT_PATH_MODE_LIBRARY` set to `ONLY` (only look in sysroot for libraries)
- `CMAKE_FIND_ROOT_PATH_MODE_INCLUDE` set to `ONLY` (only look in sysroot for headers)
- Removal of Threads package detection (adds a `set(CMAKE_THREAD_LIBS_INIT "")` and `set(Threads_FOUND TRUE)` shim)
- Pre-emptive stripping of `-lpthread`, `-lrt`, `-ldl` via CMake variable overrides
- Pre-emptive addition of `-lsocket` to default link libraries
- Disabling of CMake's compiler feature detection caching

**Why is this dynamically generated rather than a fixed template?**
Because the correct toolchain file depends on the detected QNX SDP installation paths, the target architecture, and the specific issues found in the project's CMakeLists.txt. A fixed template would require manual editing — the whole point of `foundry port` is zero manual intervention.

### 5.6.3 — Meson Cross File Generation
For Meson projects, generate a Meson cross-compilation definition file:

**What the cross file contains:**
- `[binaries]` section: `c = 'qcc'`, `cpp = 'q++'`, `ar`, `strip` pointing to the correct QNX binutils
- `[host_machine]` section: `system = 'qnx'`, `cpu_family = 'x86_64'` (or `aarch64`), `cpu = 'x86_64'`, `endian = 'little'`
- `[properties]` section: sysroot path, include paths
- `[built-in options]` section: pre-set link args to add `-lsocket` and remove Linux-only libraries

### 5.6.4 — Autotools Configure Script Preparation
For Autotools projects, the toolchain setup is not a file but a set of environment variables and configure flags:

**Environment variables to set:**
- `CC=qcc -Vgcc_ntox86_64` (the full target-qualified compiler invocation)
- `CXX=q++ -Vgcc_ntox86_64`
- `AR=ntox86_64-ar`
- `STRIP=ntox86_64-strip`
- `RANLIB=ntox86_64-ranlib`
- `PKG_CONFIG_PATH` pointing to the QNX sysroot's pkg-config directory (if it exists)
- `PKG_CONFIG_SYSROOT_DIR` pointing to the QNX sysroot

**Configure flags to pass:**
- `--host=x86_64-pc-nto-qnx8.0.0` (the QNX host triple)
- `--build=$(gcc -dumpmachine)` (the host machine triple)
- `--prefix=/usr` (install prefix within the sysroot)
- `--disable-shared` or `--enable-static` depending on configuration preferences
- Project-specific flags discovered during analysis (e.g., `--disable-threads` for projects where thread library detection would fail)

**The configure step challenge:** Autotools `configure` scripts often run small test programs to detect capabilities. These test programs are compiled for the host by default but must be compiled for the QNX target. The environment variable setup above handles this for most projects, but some configure scripts hard-code assumptions about POSIX capabilities that are not met on QNX. These failures manifest as "feature not found" messages that cause silent misconfiguration — not compile errors. The pipeline watches for these patterns in the configure output and flags them as warnings.

### 5.6.5 — Plain Make Toolchain Injection
For Makefile projects, the toolchain setup is injected as environment variables and potentially via a companion `Makefile.qnx` that overrides the relevant variables:

**Variables to inject:**
- `CC`, `CXX`, `AR`, `STRIP`, `RANLIB` — same as Autotools
- `CFLAGS` — add QNX-specific flags (`-D_QNX_SOURCE`)
- `CXXFLAGS` — same
- `LDFLAGS` — add `-lsocket`, remove `-lpthread` etc.
- `DESTDIR` — install target within workspace

**The Makefile injection risk:** Plain Makefiles are the most dangerous build system to inject into because they vary enormously. Some Makefiles don't use `$(CC)` and hardcode `gcc`. Some append to `CFLAGS` after the override. Some use recursive make with different variable scopes. The pipeline handles this by analyzing the Makefile before injection and warning about patterns that may not respect the injected variables.

### 5.6.6 — Initial Flag Application (Pre-Build Fixes)
Based on the build system analysis, apply a set of pre-build fixes before the first compile attempt. These are fixes that are known to be needed regardless of what the compiler will say:

**Pre-build fixes applied automatically:**
- Bump `cmake_minimum_required` to 3.21 if below that (CMake QNX support issues)
- Remove `find_package(Threads REQUIRED)` and add the qnxcompat shim (or add correct QNX threading setup)
- Inject the generated toolchain file reference into CMakeLists.txt (via `-DCMAKE_TOOLCHAIN_FILE=...` flag, not by modifying CMakeLists.txt itself)
- For shim mode: add `libqnxcompat` to the link targets in CMakeLists.txt or Makefile

These pre-build fixes are recorded in the port state as "iteration 0" fixes — they happened before the first compile attempt.

---

## PHASE 5.7 — Stage 5: Initial Build Attempt

### 5.7.1 — The Build Invocation
With the toolchain configuration in place, attempt the first build. The build invocation is specific to the detected build system:

**CMake build:**
1. Run cmake configuration: `cmake -S <source-dir> -B <build-dir> -DCMAKE_TOOLCHAIN_FILE=<generated-toolchain> -DCMAKE_BUILD_TYPE=Release`
2. Run cmake build: `cmake --build <build-dir> --parallel <cpu-count>`

**Meson build:**
1. Run meson setup: `meson setup <build-dir> <source-dir> --cross-file <generated-cross-file>`
2. Run meson compile: `meson compile -C <build-dir>`

**Autotools build:**
1. If `configure` does not exist but `configure.ac` does: run `autoreconf -fi` to generate configure (requires autotools on host)
2. Run configure with the flags from Section 5.6.4
3. Run `make -j<cpu-count>`

**Plain Make build:**
1. Run `make` with the injected environment variables from Section 5.6.5

### 5.7.2 — Output Streaming Strategy
The build process can run for anywhere from 2 seconds (small project) to several minutes (large project). The user must see meaningful feedback throughout:

**Real-time streaming:** Pipe both stdout and stderr from the build process through a stream parser that:
- Shows the current file being compiled (extracted from the qcc invocation lines)
- Shows a live error count (incrementing as errors are detected in the stream)
- Shows compilation progress: "Compiling file 23 of 147"
- Buffers the complete output for post-build analysis

**The important distinction:** The stream display during the build is for user feedback only. The authoritative error analysis happens on the complete captured output after the build finishes (or fails). This is because some errors only become clear in context: a header missing error might be a consequence of a preprocessor define missing earlier in the same file, which only becomes apparent when looking at the complete error sequence.

### 5.7.3 — Build Failure Classification
When the build fails, classify the failure type before attempting error analysis:

**Classification 1: Compiler errors** — qcc exited with errors; the error output contains parseable diagnostic lines. This is the expected case — proceed to Stage 6.

**Classification 2: Configure failure** — the cmake or meson configuration step failed before any C files were compiled. This often means: missing dependency, unsupported platform assertion in CMakeLists.txt, or a required tool not found. This requires different handling than compile errors.

**Classification 3: Linker errors** — the compilation succeeded but linking failed. These are a subset of the 37 rules (rules 1-4 and 36) and are handled by the error parser.

**Classification 4: Tool not found** — `cmake`, `make`, or another required tool was not found. This should have been caught in pre-flight but could slip through. Report clearly and suggest `foundry doctor`.

**Classification 5: Out of disk space** — build directory grew too large. Report disk usage and suggest freeing space or reducing parallel compilation.

### 5.7.4 — Successful First Build (Rare but Possible)
If the first build succeeds (no errors), it means the project was already QNX-compatible or the pre-build toolchain injection was sufficient. Skip stages 6-9 and proceed directly to Stage 10 (QEMU deployment). Report this as a "clean port — no source changes required."

---

## PHASE 5.8 — Stage 6: Error Parsing & Diagnostic Extraction

### 5.8.1 — The Error Parsing Challenge
qcc produces error output in a GCC-compatible format, but with QNX-specific additions. The parser must handle:
- Single-line errors: `file.c:42:13: error: 'epoll_create1' was not declared in this scope`
- Multi-line errors: the first line is the primary error; subsequent indented lines are "notes" and "caret" lines (showing the exact column with a visual pointer)
- Linker errors: `ld: undefined reference to 'pthread_create'` — no file/line, just a symbol name
- Warning messages mixed with errors — must be distinguished
- Preprocessor errors: `file.c:5:10: fatal error: sys/epoll.h: No such file or directory` — slightly different format
- Include-chain notes: `In file included from file.c:3:` — these establish context but are not errors themselves
- Template instantiation errors (C++): lengthy chains of "required from here" notes before the actual error

### 5.8.2 — The Diagnostic Struct
Each parsed diagnostic has the following fields:
- **File path:** relative to the project root (normalized — the compiler often outputs absolute paths)
- **Line number:** 1-indexed
- **Column number:** 1-indexed (may be absent for linker errors)
- **Severity:** `error`, `warning`, `note`, `fatal error`
- **Message text:** the raw error message string (the full text, not truncated)
- **Error code:** if present (some GCC errors have codes like `[-Wunused-variable]`)
- **Include chain:** if the error occurs inside an included file, the chain of includes that led there
- **Continuation lines:** the caret and context lines that follow a primary error
- **Diagnostic ID:** a unique identifier computed by hashing (file, line, normalized-message)

### 5.8.3 — The Parsing Algorithm

**Pass 1 — Line classification:**
Scan every line of the build output and classify it:
- Compiler invocation lines (begin with `qcc` or the full path) — skip
- Primary diagnostic lines (match the pattern `<file>:<line>:<col>: <severity>: <message>`)
- Include context lines (begin with `In file included from` or `from`)
- Continuation lines (the visual caret pointer line and the code context line)
- Note lines (severity is `note:`)
- Linker error lines (begin with `ld:` or end with `undefined reference`)
- CMake/make driver lines — skip (meta-information about which target is being built)

**Pass 2 — Diagnostic grouping:**
Group continuation lines with their primary diagnostic. A primary error line is followed by:
- Zero or more note lines (elaboration)
- Exactly one code context line (the source code at the error location)
- Exactly one caret line (the visual pointer to the column)
- Zero or more "required from here" lines (C++ template expansion chain)

**Pass 3 — Include chain resolution:**
For each error that occurs inside an included file, resolve the full include chain (which file included the file that included the file where the error actually is). This is needed for the rule matcher because some rules apply to the including file, not the included file.

**Pass 4 — Deduplication:**
Remove true duplicates (the same error reported for the same location by different build targets). Keep the first occurrence only.

**Pass 5 — Linker error normalization:**
Linker errors have a different format. Normalize them to fit the diagnostic struct:
- File: `<linker>` (synthetic placeholder)
- Line: 0
- Column: 0
- Message: the full linker error text, with the undefined symbol name extracted into a separate field

### 5.8.4 — Error Categorization (Pre-Rule-Match)
Before matching against the 37-rule database, do a quick pre-categorization to understand the error landscape:

**Category counts:**
- Missing header files (`fatal error: sys/epoll.h: No such file or directory`)
- Undefined functions (`error: undefined reference to 'epoll_create1'`)
- Undefined macros (`error: 'EPOLLONESHOT' was not declared`)
- Linker errors (`ld: undefined reference to`)
- Compilation failures (errors that don't fit the above — often cascading errors from earlier failures)

**The cascade problem:** When a header file is missing, every symbol from that header generates an "undefined" error. These can produce dozens of errors from a single root cause. The categorization identifies potential cascade roots — a missing header that, if fixed, would likely eliminate many subsequent errors. The rule matcher prioritizes cascade root fixes.

### 5.8.5 — Error Priority Queue
Build a priority queue of errors for the rule matcher, ordered by:
1. **Cascade roots first** — missing headers that are likely causing many other errors
2. **Linker errors second** — these are often quick fixes (add/remove a `-l` flag)
3. **Fatal errors third** — `fatal error:` severity means compilation halted; nothing after this point can be trusted
4. **Regular errors** — in file/line order

This ordering ensures the most impactful fixes are applied first, maximizing the probability that the next rebuild resolves the most errors.

---

## PHASE 5.9 — Stage 7: Rule Matching

### 5.9.1 — The 37-Rule Database Architecture
The rule database is not a simple list of regex patterns. Each rule is a rich data structure:

**Rule fields:**
- **Rule ID:** integer 1-37
- **Category:** one of: `Linker`, `Header`, `API`, `Sockopt`, `Define`, `BuildSystem`
- **Fix type:** one of: `linker-flag-remove`, `linker-flag-add`, `header-replace`, `header-guard`, `api-replace`, `api-shim`, `define-add`, `define-guard`, `sockopt-guard`, `cmake-inject`, `cmake-flag-strip`
- **Error pattern:** a list of patterns that match against the diagnostic message text. Each pattern is a regex with named capture groups that extract variable parts (like symbol names, header file names).
- **File pattern:** optional — the fix only applies if the error occurs in files matching this pattern
- **Context pattern:** optional — additional conditions on the surrounding context (is the error inside a function? inside an `#ifdef`? inside a template?)
- **Fix description:** human-readable description of what the fix does
- **Fix data:** the information needed to construct the fix (replacement header path, removed flag name, added flag name, shim function signature, etc.)
- **Confidence:** how reliable this rule is (HIGH = almost always correct, MEDIUM = usually correct, LOW = heuristic)
- **Cascade indicator:** if fixing this rule is likely to resolve other errors too
- **Upstream-friendliness:** whether the fix is suitable for an upstream PR (pure QNX addition without breaking Linux) or requires a QNX-only code path

### 5.9.2 — The 37 Rules — Full Catalog with Matching Logic

**LINKER RULES (Rules 1-4, 36):**

*Rule 1 — Add `-lsocket`:*
Matches: linker error with `undefined reference to 'socket'` OR `undefined reference to 'connect'` OR `undefined reference to 'bind'` OR `undefined reference to 'listen'` OR `undefined reference to 'accept'` OR any other BSD socket API
Fix: inject `-lsocket` into the build system's link libraries
Why: on QNX, socket APIs are in `libsocket.so`, not in `libc`. On Linux they are in `libc`.

*Rule 2 — Remove `-lpthread`:*
Matches: compiler warning `library 'pthread' is unnecessary` OR build system link failure when `-lpthread` is passed to qcc (qcc rejects it because pthreads are built into libc on QNX)
Matches also: static analysis of CMakeLists.txt or Makefile containing `-lpthread`
Fix: remove `-lpthread` from link libraries in the build system configuration

*Rule 3 — Remove `-lrt`:*
Same as Rule 2 but for `-lrt` (POSIX realtime extensions — in libc on QNX)

*Rule 4 — Remove `-ldl`:*
Same as Rule 2 but for `-ldl` (dynamic linking — in libc on QNX)

*Rule 36 — Strip libraries from pkg-config/CMake:*
Matches: build system is using pkg-config output or CMake `find_package(Threads)` and injecting `-lpthread -lrt -ldl` as a cluster
Fix: in patch mode, modify the CMakeLists.txt or pkg-config override to strip these flags; in shim mode, inject a CMake variable override that strips them

---

**HEADER RULES (Rules 5-12, 25-29):**

*Rule 5 — epoll.h:*
Matches: `fatal error: sys/epoll.h: No such file or directory`
Patch fix: replace `#include <sys/epoll.h>` with `#include <qnxcompat/epoll.h>` and add a `#ifdef __QNX__` guard OR add `#elif defined(__QNX__)` platform block
Shim fix: add `#include <qnxcompat/epoll.h>` before the missing include (requires libqnxcompat)
Cascade: fixing this likely eliminates all `EPOLLIN`, `EPOLLOUT`, `epoll_create1`, `epoll_ctl`, `epoll_wait` undefined errors

*Rule 6 — eventfd.h:*
Matches: `fatal error: sys/eventfd.h: No such file or directory`
Patch fix: `#ifdef __QNX__` guard with pipe-based replacement OR `#include <qnxcompat/eventfd.h>`
Shim fix: include libqnxcompat eventfd header

*Rule 7 — timerfd.h:*
Matches: `fatal error: sys/timerfd.h: No such file or directory`
Same pattern as Rules 5-6

*Rule 8 — signalfd.h:*
Matches: `fatal error: sys/signalfd.h: No such file or directory`
Patch fix: replace with `sigwaitinfo()` — this is a more invasive fix because signalfd has different usage patterns; patch mode inserts a `#ifndef __QNX__` guard around the include and all usages, with QNX alternatives in the else branch

*Rule 9 — memfd_create:*
Matches: `error: 'memfd_create' was not declared` or missing header `linux/memfd.h`
Shim fix: include libqnxcompat memfd header
Patch fix: replace with `shm_open` + `shm_unlink` pattern (more complex, applied with AST awareness)

*Rule 10 — prctl.h:*
Matches: `fatal error: sys/prctl.h: No such file or directory`
Fix: add `#ifdef __linux__` guard around the include and all `prctl()` call sites
(prctl is Linux-process-control specific with no QNX equivalent — the calls must be conditionally compiled out)

*Rule 11 — sendfile.h:*
Matches: `fatal error: sys/sendfile.h: No such file or directory` OR `error: 'sendfile' was not declared`
Patch fix: replace `sendfile()` call sites with a `read()` + `write()` loop implementation using an AST-level function replacement

*Rule 12 — linux/futex.h:*
Matches: `fatal error: linux/futex.h: No such file or directory`
Fix: replace with POSIX mutex/condvar based synchronization — this is high-complexity; in patch mode, add a `#ifdef __linux__` guard; in shim mode, document as "manual fix required" with guidance

*Rule 25 — linux/*.h includes:*
Matches: any `fatal error: linux/ANYTHING.h: No such file or directory`
Fix: scan the including file for all `linux/*.h` includes and wrap each in `#ifndef __QNX__` guards; for each guarded-out include, add a comment noting what QNX alternative should be used (varies by specific header)

*Rule 26 — elf.h path differences:*
Matches: `fatal error: elf.h: No such file or directory`
Fix: replace with QNX-specific include path; add `#ifdef __QNX__` variant pointing to the correct location in the QNX sysroot

*Rule 27 — malloc.h → stdlib.h:*
Matches: `fatal error: malloc.h: No such file or directory`
Fix: replace `#include <malloc.h>` with `#include <stdlib.h>` — this is a pure text replacement that is safe to do even without full AST parsing

*Rule 28 — features.h:*
Matches: `fatal error: features.h: No such file or directory`
Fix: add `#ifdef __linux__` guard around the include. `features.h` is a glibc-specific header that sets feature test macros; on QNX, `_QNX_SOURCE` serves a similar purpose.

*Rule 29 — execinfo.h:*
Matches: `fatal error: execinfo.h: No such file or directory`
Fix: add `#ifdef __linux__` guard; add `#ifdef __QNX__` alternative using QNX backtrace API if available, or stub out the functions if not

---

**API RULES (Rules 13-19, 30-35):**

*Rule 13 — getrandom:*
Matches: `error: 'getrandom' was not declared in this scope` OR linker `undefined reference to 'getrandom'`
Shim fix: include libqnxcompat misc header
Patch fix: AST-level replacement of `getrandom(buf, len, flags)` calls with `/dev/urandom` read pattern

*Rule 14 — sched_setaffinity:*
Matches: `error: 'sched_setaffinity' was not declared` OR `fatal error: sched.h: No such file or directory` (for the CPU_SET macros)
Shim fix: include libqnxcompat sched_compat header
Patch fix: replace with `ThreadCtl(_NTO_TCTL_RUNMASK, ...)` — requires AST-level transformation because the argument structures are different

*Rule 15 — accept4:*
Matches: `error: 'accept4' was not declared`
Shim fix: include libqnxcompat misc header
Patch fix: replace `accept4(sock, addr, len, flags)` call with `accept(sock, addr, len)` + flag-specific `fcntl` calls

*Rule 16 — pipe2:*
Matches: `error: 'pipe2' was not declared`
Same pattern as Rule 15

*Rule 17 — SOCK_NONBLOCK:*
Matches: `error: 'SOCK_NONBLOCK' was not declared`
Patch fix: add `#ifndef SOCK_NONBLOCK` guard defining `SOCK_NONBLOCK` as 0 (which causes the socket() call to not set the flag) and add a follow-up `fcntl()` call after each `socket()` call that used `SOCK_NONBLOCK`. The AST patcher locates each `socket()` call with `SOCK_NONBLOCK` in the flags and transforms it.

*Rule 18 — SOCK_CLOEXEC:*
Same pattern as Rule 17 but for `SOCK_CLOEXEC`

*Rule 19 — MSG_NOSIGNAL:*
Matches: `error: 'MSG_NOSIGNAL' was not declared`
Shim fix: include libqnxcompat misc header (the send() wrapper handles it)
Patch fix: add `#ifndef MSG_NOSIGNAL` guard defining it as 0 AND add `signal(SIGPIPE, SIG_IGN)` at program startup

*Rule 30 — inotify:*
Matches: `fatal error: sys/inotify.h: No such file or directory`
Fix: add `#ifdef __linux__` guard; this is flagged as "manual replacement needed" with guidance to use QNX's `ionotify` as the equivalent; patch mode stubs out the inotify API with no-op implementations

*Rule 31 — getauxval:*
Matches: `error: 'getauxval' was not declared`
Fix: add `#ifdef __linux__` guard with `#else` block returning 0 for all `AT_*` constants (safe no-op for most uses)

*Rule 32 — madvise Linux-only flags:*
Matches: `error: 'MADV_POPULATE_READ' was not declared` or similar `MADV_*` constants
Fix: add `#ifdef __linux__` guards around the offending `madvise()` calls; `madvise()` itself exists on QNX (POSIX) but not all flags do

*Rule 33 — CLOCK_MONOTONIC_RAW:*
Matches: `error: 'CLOCK_MONOTONIC_RAW' was not declared`
Fix: add `#ifndef CLOCK_MONOTONIC_RAW` guard redefining it as `CLOCK_MONOTONIC` — the difference between the two is Linux-specific and rarely matters for ported applications

*Rule 34 — pthread_setname_np signature:*
Matches: compile error on `pthread_setname_np(tid, name)` call — QNX takes two arguments (thread + name) while Linux's signature is the same but some versions differ
Fix: add `#ifdef __QNX__` guard with the correct two-argument form; this is a subtle signature difference that requires AST-level detection of the call site argument count

*Rule 35 — O_TMPFILE:*
Matches: `error: 'O_TMPFILE' was not declared`
Fix: add `#ifdef __linux__` guard; add `#else` block using `mkstemp()` as the QNX alternative (the two have different usage patterns — this requires AST-level function replacement, not just a define swap)

---

**DEFINE RULES (Rules 23-24):**

*Rule 23 — _GNU_SOURCE without _QNX_SOURCE:*
Matches: code uses `#define _GNU_SOURCE` or `#ifdef _GNU_SOURCE` checks without corresponding `#elif defined(__QNX__)` or `_QNX_SOURCE` define
Fix: after the `#define _GNU_SOURCE` line, insert `#elif defined(__QNX__)` + `#define _QNX_SOURCE`; alternately, add `#define _QNX_SOURCE` unconditionally before all includes in affected files

*Rule 24 — Missing __QNX__ platform guard:*
Matches: code has `#ifdef __linux__` or `#if defined(__linux__)` blocks handling Linux-specific behavior but no corresponding `__QNX__` branch
Fix: add `#elif defined(__QNX__)` branch between the `__linux__` block and any existing `#else` or after the `#endif`; the content of the QNX branch is initially a comment "TODO: QNX-specific implementation" unless the rule database has a specific equivalent

---

**SOCKET OPTION RULES (Rules 20-22):**

*Rule 20 — TCP_FASTOPEN:*
Matches: `error: 'TCP_FASTOPEN' was not declared`
Fix: wrap the entire `setsockopt()` call that sets `TCP_FASTOPEN` in `#ifdef TCP_FASTOPEN` / `#endif` guard — the feature simply becomes unavailable on QNX, which is acceptable (QNX's network stack doesn't support TCP Fast Open)

*Rule 21 — TCP_INFO:*
Same pattern as Rule 20 but for `TCP_INFO` socket option

*Rule 22 — SO_REUSEPORT:*
Matches: `error: 'SO_REUSEPORT' was not declared`
Fix: same `#ifdef` guard approach — `SO_REUSEPORT` is Linux-specific; `SO_REUSEADDR` is the POSIX equivalent and is available on QNX (though with slightly different semantics)

---

**BUILD SYSTEM RULES (Rules 36-37):**

*Rule 36:* Covered above in Linker Rules

*Rule 37 — CMAKE_SYSTEM_NAME not QNX:*
Matches: CMake configuration failure with "Could not find compiler" or "Unsupported system" because `CMAKE_SYSTEM_NAME` is not set to `QNX`
Fix: inject the generated QNX toolchain file via `-DCMAKE_TOOLCHAIN_FILE` flag; this sets `CMAKE_SYSTEM_NAME` to `QNX` automatically

### 5.9.3 — Rule Matching Algorithm
For each diagnostic in the priority queue (from Stage 6):

**Step 1 — Message text matching:**
Run the diagnostic message text against each rule's error patterns (regex with named captures). Collect all rules whose patterns match.

**Step 2 — Context filtering:**
For each candidate rule, check context conditions:
- File pattern: does the file path match the rule's file pattern (if specified)?
- Inside conditional: is the error inside an `#ifdef __linux__` block already? (if yes, applying the fix again would be wrong)
- Already fixed: has this exact fix already been applied in this iteration? (prevent duplicate fixes)

**Step 3 — Confidence ranking:**
If multiple rules match the same diagnostic, rank them by confidence (HIGH > MEDIUM > LOW). Take the highest-confidence match.

**Step 4 — Cascade identification:**
If the matched rule is marked as a cascade root (e.g., Rule 5 for `epoll.h`), mark all diagnostics whose messages reference epoll symbols as "likely resolved by Rule 5" — these are pre-emptively deprioritized so the next iteration can confirm they are gone rather than trying to fix them individually now.

**Step 5 — Rule application planning:**
Collect all matched rule-to-diagnostic pairs into a **fix plan**: an ordered list of (file, location, rule, fix-data) tuples. The fix plan is ordered to minimize conflicts:
- File-level operations first (header replacements affect all usages in a file)
- Innermost-scope operations last (call-site replacements)
- Operations on the same line are merged if possible
- Operations that modify the same AST node are de-duplicated

**Step 6 — Unmatched diagnostics:**
Diagnostics for which no rule matches are recorded as **unresolved issues**. They are shown in the porting report with the raw error message and a note "No automatic fix available — manual intervention required." These are the gaps that community rule contributions could fill over time.

---

## PHASE 5.10 — Stage 8: Fix Application (The AST Patcher)

### 5.10.1 — Why AST-Level Patching vs Regex
This is the core technical differentiator. Consider the problem of replacing `#include <sys/epoll.h>` with a guarded version:

**Regex approach** would search for the literal string `#include <sys/epoll.h>` and replace it. This breaks when:
- The include is inside a macro expansion
- The include is conditionally nested: `#if defined(HAVE_EPOLL) \n #include <sys/epoll.h> \n #endif`
- The include path has unusual whitespace: `#include    <sys/epoll.h>`
- The include is in a string literal (a weird but valid case in some metaprogramming)

**AST approach** parses the file into a syntax tree where `#include <sys/epoll.h>` is an `include_directive` node with a `path` child node containing `sys/epoll.h`. The patcher locates nodes by type and content, not by text position. It correctly handles all the above cases because the syntax tree represents the semantic structure, not the text layout.

### 5.10.2 — Tree-sitter Integration Architecture
tree-sitter is a parsing library that:
- Accepts source text and a grammar definition and produces a concrete syntax tree
- Is incremental: re-parsing after small edits is fast (re-parses only changed sections)
- Has error recovery: even syntactically broken C code produces a usable (partial) tree
- Has bindings for many languages; the grammar for C is `tree-sitter-c`, for C++ is `tree-sitter-cpp`

The patcher loads each C/C++ source file through tree-sitter and operates on the resulting tree. After applying edits, it serializes the modified tree back to source text. The serialization preserves:
- Original whitespace and formatting in unmodified sections
- Comments (tree-sitter preserves comments as nodes)
- Original line endings (LF on Linux — keep them LF)

### 5.10.3 — The Fix Application Sequence
Given the fix plan from the rule matcher, apply fixes in this order:

**Pass 1 — File-level fixes:**
These are fixes that affect the entire file structure:
- Adding a new `#define _QNX_SOURCE` near the top of the file (before the first include)
- Adding a libqnxcompat include directive

For each file-level fix:
1. Find the correct insertion point in the AST (before all includes but after any initial comments)
2. Insert the new text
3. The tree-sitter incremental parser re-parses just the modified region

**Pass 2 — Include directive replacements:**
For each header replacement fix:
1. Locate the specific `include_directive` node with the matching path
2. Build the replacement text (a `#ifdef __QNX__` guard with the correct alternative)
3. Replace the node's text span in the source

**Pass 3 — Preprocessor define additions:**
For each `#ifdef __linux__` block that needs a `#elif defined(__QNX__)` addition:
1. Locate the `preproc_ifdef` node with the matching condition
2. Locate the `#endif` node that closes it
3. Insert the new `#elif` block before the `#endif`

**Pass 4 — Call site replacements:**
For each API call that needs to be replaced (e.g., `accept4()` → `accept()` + `fcntl()`):
1. Locate all `call_expression` nodes where the `function` child matches the target function name
2. For each located call: analyze the argument list (using the AST — not regex) to understand what arguments are being passed
3. Build the replacement code (which may be multiple statements, requiring a compound statement replacement)
4. Apply the replacement

**Pass 5 — Socket option guards:**
For each `setsockopt()` call that sets a Linux-only socket option:
1. Locate the `call_expression` nodes for `setsockopt`
2. Check the third argument (the option name) against the list of Linux-only options
3. Wrap the entire call in `#ifdef <OPTION_NAME>` / `#endif`

### 5.10.4 — The Compound Statement Replacement Problem
The most complex case in the patcher: replacing a single-expression API call with a multi-statement equivalent. For example, `accept4(sock, addr, len, SOCK_NONBLOCK)` must become:
```
accept(sock, addr, len) + fcntl(result, F_SETFL, fcntl(result, F_GETFL) | O_NONBLOCK)
```
But in the original source, `accept4(...)` might be:
- A simple statement: `int fd = accept4(sock, addr, len, SOCK_NONBLOCK);`
- An argument to another function: `process(accept4(sock, addr, len, SOCK_NONBLOCK));`
- Part of a conditional: `if (accept4(sock, addr, len, SOCK_NONBLOCK) >= 0)`

Each context requires a different replacement strategy. The AST patcher analyzes the parent node of the `call_expression` to determine context and chooses the appropriate replacement:

**Simple statement context:** Replace with two statements: the `accept()` call assigning to a temporary variable, then the `fcntl()` call on that variable.

**Argument context:** Replace with a comma expression or extract to a preceding statement using a block scope.

**Conditional context:** Requires careful handling — the `accept()` call is preserved in the conditional position; the `fcntl()` call is added in the true-branch if possible, or extracted before the conditional.

This level of context-awareness is what tree-sitter enables and what regex simply cannot do.

### 5.10.5 — Write-Back and Validation
After applying all fixes for a given file:
1. Serialize the modified AST back to source text
2. Run tree-sitter parsing on the modified text to verify it still produces a valid tree (no parse errors introduced by the patching)
3. If tree-sitter finds parse errors in the modified file: **reject the patch** for this file, record the failure, and move on to the next file. Do not write a broken file.
4. If the tree is valid: write the modified text back to disk (overwriting the original in the git working tree)
5. Record the fix as applied in the port state

### 5.10.6 — Linker Fix Application
Linker fixes (add `-lsocket`, remove `-lpthread` etc.) don't modify source files — they modify build system files. These are handled separately:

**For CMake projects:**
- Locate the relevant `target_link_libraries()` call in `CMakeLists.txt`
- Use tree-sitter with the CMake grammar (or a targeted text approach for CMake's simpler syntax) to locate the argument
- Remove or add the library name

**For Makefile projects:**
- Locate the `LDFLAGS` or equivalent variable definition
- Use line-based text replacement (Makefile syntax is simple enough that tree-sitter adds complexity without benefit for this specific operation)
- Insert a new `LDFLAGS += -lsocket` line or remove the offending `-lpthread` from an existing line

**For pkg-config integration:**
- Some projects get link flags from `pkg-config` output embedded in Makefile variables like `$(shell pkg-config --libs libfoo)`
- For these, inject a `PKG_CONFIG_LIBDIR` variable pointing to a custom directory, then place a modified `.pc` file there that overrides the link flags

### 5.10.7 — Shim Mode Fix Application
In shim mode, the fix application is fundamentally different for API rules (rules 5-16, 30-35):

**What happens in shim mode:**
Instead of replacing the call site, the patcher:
1. Identifies which libqnxcompat header provides the missing API
2. Adds `#include <qnxcompat/<module>.h>` to the offending file (if not already present)
3. Does nothing else — the libqnxcompat implementation satisfies the missing symbol at link time

**Build system changes for shim mode:**
1. Add the libqnxcompat include path to the project's include directories
2. Add `-lqnxcompat` to the project's link libraries
3. These changes are made once to the build system configuration, not per-file

**When both modes apply in the same file:**
Linker fixes, CMake fixes, define fixes, and sockopt fixes are always applied in patch mode regardless of the shim/patch strategy setting. Only API and header fixes for libqnxcompat-covered APIs use shim mode. This mixing is intentional and correct.

---

## PHASE 5.11 — Stage 9: Rebuild & Convergence Check

### 5.11.1 — The Rebuild
After all fixes have been applied, run the build again. This is identical to Stage 5 (the initial build attempt) with the same streaming output and the same build system invocation.

**What is different from Stage 5:**
- The source tree has been modified by the patcher
- The toolchain configuration may have been updated (new linker flags, updated CMakeLists.txt)
- The build system may use cached CMake artifacts (the build directory from Stage 5 still exists) — this is desired for speed, but sometimes CMake's cache needs to be invalidated when build system files change

**CMake cache invalidation rule:**
If the patcher modified `CMakeLists.txt` or the toolchain file: invalidate the CMake build directory (delete `CMakeCache.txt`) to force a fresh CMake configuration. Otherwise, reuse the cache (much faster rebuilds).

### 5.11.2 — Post-Rebuild Convergence Check
After the rebuild, run the convergence check algorithm from Section 5.2.3:
1. Parse the new error output (Stage 6 again)
2. Compare the new diagnostic set to the previous iteration's diagnostic set
3. If converged (errors eliminated or reduced): record the iteration as successful progress, loop back to Stage 7 for the next batch of fixes
4. If stalled (same errors): declare stall, generate partial report, stop looping

### 5.11.3 — The Regression Handler
If new errors appear that were not present in the previous iteration, the patcher introduced a regression:

**Regression investigation algorithm:**
1. Identify which new errors appeared (fingerprints present now but not in the previous iteration)
2. Identify which fixes were applied in the previous iteration that could have caused these new errors
3. For each regression error: check if the new error is in a file that was modified by the previous iteration's patcher
4. If the regression is in a modified file: flag the specific fix that modified that file as "possibly regressive"
5. Record the regression in the port state

**Regression response options:**
- **Continue:** some regressions are temporary (a fixed header include changes what other errors are visible — the new errors are real issues that need to be fixed in subsequent iterations)
- **Revert:** if a fix is clearly regressive (the new errors outnumber the fixed errors significantly), revert that specific fix using git checkout on the specific file

**The revert decision algorithm:**
Compare the count of errors fixed by this iteration vs the count of new errors introduced. If new errors > 2× fixed errors: flag as likely regressive; revert the specific fix and try a different approach (or flag as "needs manual review").

### 5.11.4 — Iteration Commit Strategy
After each successful iteration (errors reduced, no regressions), commit the changes to the porting branch:
- Commit message: `fix(qnx): port iteration N — applied M fixes, reduced errors from X to Y`
- Commit body: list each rule applied with the files it touched
- This creates a readable git history showing the porting process step by step

### 5.11.5 — Exit Condition Summary
The loop exits when:

**Exit 1 — Success:** `len(errors) == 0` after a rebuild → proceed to Stage 10
**Exit 2 — Stall:** same errors as previous iteration → exit with partial report, show unresolved errors
**Exit 3 — Max iterations reached:** N iterations completed without success → exit with partial report
**Exit 4 — No matching rules:** errors remain but no rule matches any of them → exit with partial report and clear guidance on what needs manual fixing
**Exit 5 — Regression spiral:** multiple consecutive iterations with increasing error count → exit with partial report and recommendation to try shim mode if currently in patch mode (or vice versa)

---

## PHASE 5.12 — Stage 10: QEMU Deployment

### 5.12.1 — When This Stage Runs
Stage 10 only runs if:
- The build succeeded (Stage 9 exited with Exit Condition 1 — zero errors)
- The `--no-qemu` flag was not passed
- A QNX QEMU instance is running (checked via the QEMU manager's state file)

If `--no-qemu` was passed: skip to Stage 12 (report generation). The porting is considered complete at the binary level.

### 5.12.2 — Binary Identification
After a successful build, identify the output binary:
- For CMake builds: the binary is usually in `<build-dir>/` with the target name from `add_executable()`; CMake's output file list can be queried
- For Make builds: the binary location is less predictable; scan the build directory for newly created ELF files (check magic bytes) that were modified during this build
- For projects that produce multiple binaries: use all of them (deploy each one)
- If no binary is found: treat as a partial success (compilation succeeded but no binary was produced — this can happen for header-only libraries)

### 5.12.3 — Binary Validation Before Deploy
Before deploying to QEMU, validate the binary is a valid QNX ELF:
- Check the ELF magic bytes (`0x7f 0x45 0x4c 0x46`)
- Check the ELF OS/ABI byte (should be 0x0A for QNX on some versions, or 0x09 for FreeBSD which QNX-specific qcc may produce — this varies by qcc version)
- Check the machine type (0x3E for x86_64, 0xB7 for aarch64)
- Check that the binary was not accidentally linked against Linux system libraries (scan the dynamic section for Linux-specific `.so` references)

If validation fails: produce a clear error message explaining what is wrong (e.g., "binary appears to be linked against Linux libc — the toolchain file may not have been applied correctly")

### 5.12.4 — Deployment Sequence
1. Connect to the QEMU instance (verify it is responding via the SSH health check)
2. Create a deployment directory on the QNX instance: `/tmp/foundry-port/<repo-name>/`
3. SCP the binary to the deployment directory
4. Set the execute permission on the deployed binary via SSH (`chmod +x`)
5. If the project has any data files or shared libraries: copy those too (scan the build directory for `.so` files)
6. Record the deployment details in the port state

---

## PHASE 5.13 — Stage 11: Smoke Testing

### 5.13.1 — What a Smoke Test Is and Is Not
A smoke test is a minimal validation that the binary:
- Starts without immediately crashing
- Does not produce an obviously wrong output

A smoke test is explicitly NOT:
- A functional correctness test
- A performance test
- A regression test suite

The smoke test is valuable because it proves the binary is a valid QNX executable that runs (not just a file that happens to have the right ELF header). Many porting issues only manifest at runtime: missing shared library, wrong architecture, ABI mismatch.

### 5.13.2 — Smoke Test Strategies
Different smoke test strategies are tried in order, stopping at the first one that succeeds:

**Strategy 1 — Help flag:**
Run the binary with `--help` or `-h`. Many well-written programs exit cleanly after printing usage. A clean exit (exit code 0 or 1) with any output proves the program loaded and ran.
Detection: try `binary --help`, watch for clean exit within 5 seconds.

**Strategy 2 — Version flag:**
Run with `--version` or `-V`. Same logic.
Detection: try both flags.

**Strategy 3 — Timeout run:**
Run the binary with no arguments and kill it after 3 seconds. If it ran for 3 seconds without crashing (regardless of what it did), that is a smoke test pass.
Crash detection: watch for a non-zero exit code from a crash (SIGSEGV, SIGBUS, SIGABRT) vs a timeout kill (SIGKILL).

**Strategy 4 — Process existence:**
For server processes (daemons) that run indefinitely: run, wait 2 seconds, check if the process is still running (via SSH `ps` command), kill it. If still running after 2 seconds: pass.

### 5.13.3 — Smoke Test Pass/Fail Criteria

**PASS:** The binary:
- Loaded without a "No such file or directory" error (dynamic library found)
- Did not immediately crash (no signal delivery)
- Produced any output or ran for ≥ 2 seconds
- Exited with code 0 or 1 (not a signal)

**FAIL — Crash:**
- Exit code indicates a signal (exit code > 128 on QNX often indicates signal)
- The process ran for < 0.1 seconds (immediate crash)

**FAIL — Library not found:**
- Output contains "library not found" or "No such file or directory" with a `.so` filename
- This means a shared library was not deployed alongside the binary

**INCONCLUSIVE:**
- The binary ran for the full timeout with no output and no crash
- Classified as inconclusive rather than pass (some programs legitimately run silently, but we can't be sure)

### 5.13.4 — Smoke Test Result Handling
If the smoke test passes: record as PASSED in the port state. This is the best possible outcome.

If the smoke test fails with "library not found": identify the missing library name from the error output, check if it is a QNX system library (should be in the QEMU image) or a dependency library (should have been deployed), and report accordingly.

If the smoke test fails with a crash: capture the crash output (any signal information, any slog2 messages generated before crash), include in the porting report.

If inconclusive: record as INCONCLUSIVE with a note explaining why.

---

## PHASE 5.14 — Stage 12: Report Generation

### 5.14.1 — The Porting Report Structure
The porting report is the primary deliverable that tells the developer exactly what happened. It is both human-readable (Markdown/HTML) and machine-readable (JSON):

**Section 1 — Executive Summary:**
- Project name and upstream URL
- Exact commit that was ported (SHA + date)
- Porting verdict: FULLY PORTED / PARTIALLY PORTED / FAILED
- Build status: SUCCESS / FAILED (and at which iteration)
- Smoke test result: PASSED / FAILED / INCONCLUSIVE / SKIPPED
- Total iterations: N
- Total fixes applied: N (broken down by category)
- Files modified: N
- Remaining unresolved errors: N

**Section 2 — What Was Fixed:**
For each fix applied (grouped by rule category, then by rule):
- Rule name and description
- Number of files it was applied to
- For each file: the specific change made (before → after)
- The rationale: why this change is needed on QNX

**Section 3 — What Remains (if partially ported):**
For each unresolved error:
- The raw error message
- The file and location
- An assessment of why no automatic fix is available
- A suggested manual fix (from the rule database's "manual guidance" field)

**Section 4 — Build History:**
For each iteration:
- Iteration number
- Error count at the start of this iteration
- Rules applied in this iteration
- Error count after rebuild
- Progress: how many errors were resolved

**Section 5 — Smoke Test Results:**
- Test strategy used
- Raw output from the smoke test
- Pass/fail verdict with explanation

**Section 6 — Upstream PR Guidance:**
- Whether the fixes are suitable for upstream submission (some QNX-specific changes are not upstream-friendly)
- Link to the generated patch set
- Summary of the generated PR description

### 5.14.2 — Upstream PR Description Generation
The upstream PR description is a separate document targeted at the maintainers of the upstream Linux project. It is written in the voice of someone submitting a patch, not in the voice of a tool:

**Title:** `Add QNX 8.0 support`

**Body sections:**

*Background:*
A paragraph explaining what QNX is, who uses it, and why supporting QNX is valuable for the project (automotive, medical, industrial use cases).

*Changes:*
A categorized list of every fix applied, written in natural language:
- "Remove `-lpthread`, `-lrt`, `-ldl` from link targets — these libraries are part of `libc` on QNX and do not exist as separate libraries"
- "Guard `#include <sys/epoll.h>` with `#ifdef __linux__` — `epoll` is Linux-specific; a QNX alternative is used on QNX"
- etc.

*Testing:*
"Compiled successfully with QNX SDP 8.0's `qcc` compiler targeting x86_64. Verified with a smoke test on QNX 8.0 running in QEMU. All existing tests pass on Linux (no Linux functionality was changed)."

*Build instructions for QNX:*
The exact commands needed to replicate the build on QNX, so the upstream maintainer can verify the patch.

### 5.14.3 — Patch Set Generation
The git patch set:
1. Run `git format-patch main..qnx-port/<date>` on the porting branch
2. This produces one `.patch` file per commit (one per iteration)
3. Each patch file is a standard email-formatted git patch that can be applied with `git am`
4. Optionally combine all iteration commits into a single clean commit for upstream submission (`git rebase -i` to squash + `git format-patch -1`)

The combined single-commit patch is the preferred format for upstream submission. The per-iteration patches are kept for the developer's reference and for understanding what changed in each step.

---

## PHASE 5.15 — The 37-Rule Database Management

### 5.15.1 — Rule Database Versioning
The rule database has its own version number, independent of the QNX Foundry version. This allows:
- Updating the database (adding new rules, fixing existing ones) without a full tool release
- Tracking which version of the database was used in a porting report (for reproducibility)
- Community contributions to the database (see Section 5.15.3)

### 5.15.2 — Rule Effectiveness Tracking
Every time a rule fires (matches a diagnostic and produces a fix), record:
- The rule ID
- The project being ported
- Whether the fix was correct (did the error disappear in the next iteration?)
- Whether the fix introduced a regression

This data, accumulated across all porting runs, allows identifying:
- Rules with low effectiveness (fix is applied but error persists) → candidate for improvement
- Rules with high regression rates → candidate for increased scrutiny
- Errors that appear frequently but no rule covers → candidates for new rules

### 5.15.3 — Community Rule Contributions
The rule database is designed to accept community contributions via PRs:
- Each rule is a structured data entry (not code) — contributors can add new rules without deep knowledge of the tool's internals
- The contribution process: submit a PR with a new rule entry, including: the error pattern (shown as a real example), the fix, a test case (a minimal C file that triggers this error on QNX), and the fix verification (the corrected file)
- The CI pipeline includes a rule validation test that verifies every rule's pattern matches its example and that the fix produces valid C

### 5.15.4 — Rule Conflict Resolution
Two rules may match the same diagnostic. The resolution strategy:
- **Category conflict:** a diagnostic could be fixed as "header replacement" (Rule 5) OR "API shim" (Rule 13) — the fix strategy setting (`--fix-strategy`) determines which category takes precedence: `patch` → header replacement; `shim` → API shim
- **Confidence conflict:** two rules of the same category match the same diagnostic with different confidence levels → take the higher confidence rule
- **Explicit conflict:** some rules explicitly exclude each other (marked as "conflicts with rule N") → never apply both in the same iteration

---

## PHASE 5.16 — Performance Architecture

### 5.16.1 — Parallelism Strategy
The porter uses parallelism where it is safe to do so:

**Parallel patch application:** When the fix plan contains patches for multiple independent files (no file is both a source and a dependency of another modified file), apply them in parallel using a thread pool. Each file's AST parse → patch → write-back is independent.

**Parallel tree-sitter parsing:** Parsing all source files for rule matching can be done in parallel (each file is independent). The error list from Stage 6 gives the set of files to parse; all are submitted to a parallel task queue.

**Sequential build:** The build itself is handled by the external build tool (cmake, make) with its own `-j` parallelism. QNX Foundry does not add additional parallelism here.

### 5.16.2 — Caching Strategy
Between iterations of the fix loop, cache:
- tree-sitter parse trees for files that were NOT modified in the previous iteration (no need to reparse unchanged files)
- The CMake build directory (avoid re-running cmake configure if only source files changed)
- The diagnostic to rule matching results for diagnostics that were NOT resolved in the previous iteration (no need to re-match rules against errors we already know the fix for)

### 5.16.3 — Target Performance Benchmarks
- Stage 1 (validation): < 2 seconds
- Stage 2 (clone): depends on network; target < 30 seconds for a 10MB repo
- Stage 3 (detection): < 1 second
- Stage 4 (toolchain generation): < 2 seconds
- Stage 5 (initial build): 30 seconds - 5 minutes depending on project size
- Stage 6 (error parsing): < 1 second for up to 1000 diagnostics
- Stage 7 (rule matching): < 2 seconds for 1000 diagnostics against 37 rules
- Stage 8 (AST patching): < 5 seconds for up to 100 patches across 50 files
- Stage 9 (rebuild): 15-120 seconds (faster than initial build due to incremental compilation)
- Each subsequent iteration (stages 6-9): < 60 seconds total for most projects

**Target total porting time for a medium-sized project (spdlog, ~100 files):** under 5 minutes from clone to smoke test pass.

---

## PHASE 5.17 — Edge Cases & Special Handling

### 5.17.1 — Header-Only Libraries
Some C++ projects (nlohmann-json, cereal, cxxopts) are header-only — there is nothing to compile into a library; the headers are the product. For these:
- Build detection: if no `add_executable()` or `add_library()` with source files is found in CMakeLists.txt, classify as header-only
- Porting approach: compile a small test program that includes the library's main header
- Success criterion: test program compiles cleanly
- Smoke test: the test program runs and exits cleanly

### 5.17.2 — Projects with Many Submodules
Some large projects use git submodules (embedded dependencies). The clone must handle these:
- After clone: `git submodule init && git submodule update` to fetch submodules
- Submodule paths are part of the project's build system; they cannot be treated as independent ports
- The 37-rule database fixes apply equally to submodule source code (the patcher is not limited to the top-level project)

### 5.17.3 — Projects That Already Partially Support QNX
Some projects have existing `#ifdef __QNX__` blocks or existing QNX CI configurations. For these:
- Detect existing QNX support: scan for `__QNX__`, `__QNXNTO__`, `_QNX_SOURCE`, `nto-qnx` in source files
- Report the existing QNX support as a positive: "This project already has partial QNX support"
- Apply only the missing fixes (do not duplicate existing QNX guards)
- This prevents the patcher from adding a second `#ifdef __QNX__` block inside an existing one

### 5.17.4 — C++ Template Instantiation Error Chains
C++ template errors produce extremely long chains of "required from here" notes before the actual error. The parser must correctly identify the **root error** (the actual type mismatch or missing API) rather than the cascade of template instantiation notes. The algorithm:
- Collect all notes in an instantiation chain
- The last note in the chain (the most deeply nested) is the actual error
- The root file and line is the first "required from here" (the original call site)
- Apply the fix to the root file at the original call site, not to the template definition

### 5.17.5 — Circular Include Problems
Some projects have include files that include each other in a way that causes the error to appear in an unexpected file. The AST patcher's include chain analysis (from Stage 6) handles this by tracking the full include chain and applying the fix to the correct point in the chain.

---

## PHASE 5.18 — Phase 5 Definition of Done

### How to know Phase 5 is complete:

**Core pipeline:**
- ✅ `foundry port https://github.com/gabime/spdlog` completes in patch mode with zero compile errors
- ✅ `foundry port https://github.com/gabime/spdlog` completes in shim mode with zero compile errors
- ✅ `foundry port https://github.com/nlohmann/json` completes (header-only library)
- ✅ `foundry port https://github.com/zlib-ng/zlib-ng` completes (Autotools project)
- ✅ The porting report is generated in Markdown, HTML, and JSON formats
- ✅ The upstream PR description is generated and contains all applied fixes in human-readable form
- ✅ The git patch set is generated with correctly formatted `.patch` files

**37-rule database:**
- ✅ All 37 rules have matching patterns that correctly identify their target errors
- ✅ All 37 rules have fixes that actually resolve the errors (verified on real projects)
- ✅ No rule causes a regression when applied (verified on the test fixture project)

**AST patcher:**
- ✅ Include directive replacement works for all tested header scenarios (simple, nested in ifdef, with unusual whitespace)
- ✅ Call site replacement works for all context types (statement, argument, conditional)
- ✅ Compound statement replacement works correctly for accept4 and pipe2
- ✅ Patcher never produces invalid C/C++ (tree-sitter validation catches all regression attempts)

**Auto-fix loop:**
- ✅ Convergence check correctly detects stall (same errors twice in a row)
- ✅ Max-iterations safety valve stops the loop at the configured limit
- ✅ Regression detection correctly identifies regressive patches
- ✅ Iteration commits produce a readable git history

**QEMU deployment:**
- ✅ Deployed binary runs on QNX 8.0 in QEMU
- ✅ Smoke test passes for spdlog test binary
- ✅ Library-not-found errors are detected and reported with the specific missing library name

**Performance:**
- ✅ Full pipeline (clone → smoke test) for spdlog completes in under 5 minutes
- ✅ Each fix iteration (stages 6-9) completes in under 60 seconds for spdlog

**Edge cases:**
- ✅ Header-only library correctly detected and handled
- ✅ Existing QNX support in a project is detected and not overwritten
- ✅ Projects with submodules clone and build correctly

> **Once all checks above are green, Phase 5 — the star feature — is done. The core value proposition of QNX Foundry is proven. Move to Phase 6 — `foundry migrate`.**