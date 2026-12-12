# QNX Foundry — Tech Stack (High-End, Hybrid)

Date: 12 Dec 2026. Idea locked from `docs/11-MASTER-IDEA-CLEAR.md`.
Name: **QNX Foundry** (`qnx-foundry` — check free on GitHub/Devpost before public repo).
Category: **4 — Developer Tooling & Host Tools**. Licence: Apache 2.0.
Rule: judges score what runs. This stack is fast on the host AND real on QNX target hardware/QEMU. No fake claims.

## 1. Decision in one line

**Go for the host tool. C/C++ for QNX target code. Rust for one fast parser module.**
Python stays only as glue scripts if needed (report helpers, codelab snippets), never as the core.

Why hybrid wins:
- Go = one fast binary, no install pain, strong process/QEMU control, easy CI. Judges run it in one command.
- C/C++ = the only correct way to prove QNX target work (qcc, resource managers, `libqnxcompat`, drivers templates). Hardware talk needs target code.
- Rust = speed + safety for heavy parsing (.kev/traceprinter, slog2, buildfiles). Small, testable, optional — it cannot sink the whole build.

## 2. Options checked (fair rating)

| Host language | Speed/perf | Hardware/QEMU control | Build speed (3 days) | Install for judges | Verdict |
|---|---|---|---|---|---|
| Python + Typer/Rich | Low–Med (startup + GIL) | Med (subprocess only) | Fast | pip pain, version drift | Rejected as core. Pasted spec used this. Too "script" for a platform claim. |
| **Go 1.22+** | **High** (compiled, goroutines, low memory) | **High** (exec, signals, serial/SSH, parallel jobs) | **Fast** (simple, batteries included) | **One static binary** | **CHOSEN host core.** |
| Rust (whole CLI) | Highest | High | Slow (borrow checker, crates) | One binary, but build time long | Rejected as whole CLI now. Chosen for parser module only. |
| C++ (whole host CLI) | High | High | Med–Slow | Build pain for judges | Rejected. Keep C++ for target demo code only. |

## 3. Stack by layer

### 3.1 Host CLI — Go (the product)
- Language: Go 1.22+, module `github.com/<user>/qnx-foundry`, binary name `foundry`.
- CLI: Cobra (commands, flags, completion, help) — industry standard, clean UX.
- TUI dashboard (vision, last): Bubble Tea + Lip Gloss (Charm). Fast terminal UI, no Python runtime. Cut from demo if unfinished.
- Terminal output: styled tables + `--json` machine output on every command (CI-ready). Colours off when not a TTY.
- Concurrency: goroutines + worker pool for parallel build jobs (`-j` pass-through to make/ninja), QEMU + SSH + build run in parallel safely, context cancellation (Ctrl-C stops QEMU cleanly, no orphans).
- Process control: `os/exec` with streaming stdout/stderr (live build logs, no buffering), timeouts per step, exit-code capture, working-directory isolation per port job.
- File/template engine: Go `embed` for scaffold templates (app/service/resmgr/port/bsp) — templates ship inside the binary, zero path bugs.
- Rules DB: versioned YAML files in repo (`rules/*.yaml`) loaded at runtime. Each rule = pattern, fix, source link, test case. Start 12–15 verified, grow to 35+ only when tested (see §6).
- Git: call `git` CLI (clone, format-patch, branch) — reliable, no library lock-in.
- Config: flags > env (`QNX_TARGET`, `QNX_HOST`, `FOUNDRY_*`) > config file. No config file needed for demo.
- Tests: Go `testing` + golden-file tests for doctor/rules/report output. `go vet` + staticcheck in CI.

### 3.2 Fast parser module — Rust (small, optional, high value)
- Crate: `foundry-parse` (library + tiny CLI `foundry-parse <file>`).
- Jobs: parse `traceprinter` output, `.kev` summaries, `slog2info` logs, mkifs `.build` files. Rust is ideal here: fast text scanning, no garbage, safe memory.
- Interface: reads file/stdin, writes JSON to stdout. Go calls it as subprocess. If Rust part fails to build, Go falls back to built-in Go parser for the demo path — Rust must never block submission.
- Why not whole Rust CLI: build risk. Why include Rust at all: proves high-end systems skill, gives real speed on large traces/logs, satisfies "Rust/Go/C++ control" ask without betting the project on it.

### 3.3 QNX target code — C / C++17 (the proof)
Built ONLY with `qcc` for QNX 8.0 (`-Vgcc_ntox86_64` or `-Vgcc_ntoaarch64le`). Host gcc output never counts as proof.
- `libqnxcompat` (C17): ONLY missing pieces with QNX tests — timerfd-style helper on `timer_create`+pulse, signalfd-style helper, memfd-style helper on `shm_open`. Do NOT rebuild epoll/eventfd: QNX already ships `-lepoll`/`-leventfd` (see 09 doc). Each helper ships with a test binary that runs on QNX/QEMU.
- Scaffold `resmgr` template (C): real `resmgr_attach`, `ionotify`, `/dev/<name>` read/write — this is QNX-specific tech evidence.
- Scaffold `service` template (C++17): slog2 logging, signal handling, clean shutdown.
- Proof port target code: upstream library source + our QNX patches (one patch per fix).

### 3.4 Build system for ports (inside `foundry port`)
- Detect: CMake / Meson / Autotools / plain Makefile (file sniffing + `cmake -LA` probe).
- Generate: QNX CMake toolchain file (`CMAKE_SYSTEM_NAME=QNX`, qcc compilers, sysroot) or Meson cross file or Autotools host triplet (`x86_64-pc-nto-qnx8.0` style — verify on SDP).
- Run: bounded fix loop (default max 5 rounds). Parse qcc/ld errors -> match YAML rules -> apply patch -> rebuild. Stop honestly when a rule is missing; report, never fake pass.
- Parallel: pass `-j $(nproc)` to make/ninja; cap memory so QEMU + build do not starve each other.

### 3.5 QEMU + hardware interaction
- QEMU: `qemu-system-x86_64` and/or `qemu-system-aarch64`, `-M virt` (aarch64) / `-m 2048 -nographic -serial mon:stdio`, virtio-net, SSH port-forward (host 2222 -> target 22), KVM acceleration detected and used when available (`-accel kvm` or `tcg` fallback, reported honestly).
- Image: QNX `mkqnximage` from SDP 8.0. Boot wait = poll SSH until ready (timeout + clear error), never fixed sleeps only.
- Deploy/test: `scp` binary + test script to target, run over `ssh`, capture exit code + stdout as evidence. Serial console capture for boot logs.
- Doctor checks real hardware path: CPU arch, KVM device (`/dev/kvm`), RAM/disk, `ssh/scp/git/make/cmake` presence, `$QNX_TARGET/$QNX_HOST`, `qcc` version string, licence folder, QEMU version.
- Future hardware (roadmap only): Raspberry Pi 5 target path (same `deploy/test` commands, different address). Do not claim Pi support until tested on a Pi.

### 3.6 Data, reports, CI
- Report: Markdown + HTML (Go templates) + JSON (schema-versioned). Same data, three views.
- Patches: `git format-patch` (one commit per fix) + PR description draft (upstream URL, QNX version, test counts).
- CI (GitHub Actions): Go build/test, Rust parser test, YAML rule validation, shellcheck. QNX build in CI only if SDP licence handling works per QNX Nov 2026 recipe (oras/GHCR or custom image) — otherwise local QEMU proof + recorded evidence, stated honestly.
- Licence: Apache 2.0 for Foundry + templates. Proof port keeps upstream licence (check before picking).

## 4. Module -> stack map

| Module | Go host | Rust parser | C/C++ QNX target | QEMU/qcc |
|---|---|---|---|---|
| doctor | ✅ core | — | — | checks only |
| scaffold | ✅ embed templates | — | ✅ template code | template scripts |
| port ⭐ | ✅ loop, git, reports | error-log parse help | ✅ proof port + patches | ✅ build + QEMU tests |
| migrate | ✅ scanner | source scan speed | — | — |
| analyze | ✅ CLI/report | ✅ .build + slog2 parse | — | — |
| qemu | ✅ lifecycle | — | — | ✅ mkqnximage, ssh |
| trace | ✅ wrapper | ✅ traceprinter parse | — | ✅ tracelogger on target |
| dashboard | ✅ Bubble Tea | — | — | reads state files |
| libqnxcompat | links via port | — | ✅ C library + tests | ✅ qcc + QEMU test |

## 5. Performance / efficiency design (what "high-end" means here)

- One static Go binary: startup in milliseconds, no Python env, judges run it anywhere.
- Streaming, not buffering: build/QEMU logs show live; huge logs go to file, UI shows tail.
- Bounded loops: max fix rounds, per-step timeouts, disk-space check before clone/build.
- Cache: clone cache + ccache-style reuse of unchanged objects (make/ninja incremental by default).
- Memory discipline: Rust parser handles 100 MB+ traces without loading all into Go strings; Go passes file paths, not contents.
- Reproducibility: pin tool versions in doctor output (qcc, QEMU, Go, Rust, CMake); report records them.
- No orphan processes: every child (QEMU, ssh, build) tracked, killed on exit/Ctrl-C.

## 6. Corrections to the pasted final spec (must fix before submission)

1. **Prize math wrong.** One project wins at most ONE bonus. Max stack = Grand $10,000 + 1 bonus $3,500, OR Category $4,000 + 1 bonus $3,500. Target: Best Codelab. Trace wrapper alone will not beat rtcheck-class tools for Best QNX Tech.
2. **"35+ rules" and "spdlog" demo are claims, not proof.** Ship only rules with a test case. Pick proof library after oss.qnx.com/qnx-ports check (spdlog is C++ header-heavy — verify a small test suite actually runs on QNX before promising it on video).
3. **epoll/eventfd shim duplicates QNX.** QNX ships `-lepoll`/`-leventfd`. `libqnxcompat` = missing pieces only (timerfd/signalfd/memfd-style), each QEMU-tested.
4. **"Open-source for QNX is essentially non-existent" is outdated.** oss.qnx.com has ~2,500+ packages. Say: gap is specific libraries + upstream CI verification (QNX's own words).
5. **Dashboard is not proof of product.** Unfinished TUI hurts. Demo terminal/HTML reports first; TUI last.
6. **Python core dropped.** Go core + Rust parser + C/C++ target replaces the pasted Python/Typer/Textual stack. Reasons in §2.

## 7. Repo layout (target shape, not built yet)

```
qnx-foundry/
  cmd/foundry/main.go        # Cobra CLI entry
  internal/{doctor,scaffold,port,migrate,analyze,qemu,trace,dashboard}/
  rules/*.yaml               # fix rules + tests
  templates/{app,service,resmgr,port,bsp}/   # embedded via go:embed
  compat/                    # libqnxcompat C source + QNX Makefile + tests
  parser-rs/                 # Rust foundry-parse crate
  examples/proof-port/       # patches, build files, QEMU test evidence
  docs/                      # README, codelab tutorial, reports (samples)
```

## 8. Build order (submission core first, vision after)

1. Base proof: SDP 8.0 + QEMU boot + qcc hello-world on QNX. (Gate: if this fails, stop and fix.)
2. Go CLI skeleton + `doctor` + `qemu boot/deploy/test`.
3. `port` on ONE verified small library: toolchain gen, 12–15 tested rules, QEMU tests, patches + report.
4. Submission core freeze: README (works-today vs roadmap), codelab, <3 min video, Devpost.
5. Stretch in order: `analyze` (Rust parser) -> `migrate` -> `scaffold` polish -> `trace` -> `libqnxcompat` helpers -> dashboard.
6. Post-submission: keep building per roadmap; update repo honestly, never rewrite submitted claims.

## 9. Open decisions

- [ ] Fresh-name check passed? (`qnx-foundry` on GitHub + Devpost)
- [ ] SDP 8.0 + QEMU + qcc hello-world today? Owner: ______
- [ ] Proof library shortlist (2–3, oss.qnx.com check)? Owner: ______
- [ ] Approve this stack? Then code architecture (file-by-file) is next.
