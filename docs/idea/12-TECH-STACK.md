# QNX Foundry — Tech Stack (Rust + C, User-Chosen 12 Dec 2026)

Date: 12 Dec 2026. Idea locked from `docs/11-MASTER-IDEA-CLEAR.md`.
Name: **QNX Foundry** (`qnx-foundry` — verify free on GitHub/Devpost before public repo).
Category: **4 — Developer Tooling & Host Tools**. Licence: Apache 2.0.
Supersedes the earlier Go-core draft in this file. Go is now only a fallback option, not the plan.

## 1. Decision in one line

**Rust for the host tool. C for QNX target code (`libqnxcompat`, workloads, templates).**
One static binary `foundry` for judges. QNX target proof always with `qcc` for SDP 8.0.

Why Rust wins here (user decision + evidence):
- Judges for a real-time OS expect systems software. Every busy competitor uses Python/Node. Rust sends a clear "systems team" signal.
- One static binary, no pip/runtime pain. Fast startup. Strong process control for qcc/QEMU/ssh.
- Tree-sitter (parser tool) gives syntax-tree analysis of C/C++ source, not only text search.
- Rust has QNX targets for SDP 8.0+ (see §2). That is a roadmap story no Python tool can tell.

## 2. Verified: Rust on QNX SDP 8.0

Source: Rust platform support docs.

- `aarch64-unknown-qnx` = ARM64, QNX SDP 8.0+. `target_os = "qnx"`, no `target_env` for 8.0.
- `x86_64-pc-qnx` = x86_64, QNX SDP 8.0+. QNX 8.0 uses only the io-sock network stack.
- Tier: **3**. Meaning: Rust code has support, but the Rust project does not build or test these targets in automation. They may or may not work. No official builds.
- Sources:
  - https://doc.rust-lang.org/stable/rustc/platform-support.html
  - https://doc.rust-lang.org/stable/rustc/platform-support/nto-qnx.html
  - https://doc.rust-lang.org/stable/rustc/print.html (target spec code)

Honest use: "Foundry is built in Rust; Rust Tier 3 targets exist for QNX SDP 8.0+ (`x86_64-pc-qnx`, `aarch64-unknown-qnx`), so a future on-target build is possible." Do NOT claim the full CLI runs on QNX unless you build and test it. Roadmap only for v1.

## 3. Stack by layer

### 3.1 Host CLI — Rust (the product)
- Workspace: Cargo workspace. Start with FEW crates (see §5). Do not make 6 crates on day 1.
- CLI: `clap` v4 + derive. Subcommands: `doctor`, `scaffold`, `port`, `migrate`, `analyze`, `qemu`, `trace`, `dashboard`.
- Async/process: `tokio` + `tokio::process` for qcc/QEMU/ssh/scp. Streaming stdout/stderr, timeouts, kill-on-exit (no orphan QEMU).
- Source analysis: `tree-sitter` + `tree-sitter-c` + `tree-sitter-cpp` for AST-aware patches in `port`/`migrate`. Keep regex (`regex` crate) for compiler/linker error text. AST is a differentiator only when tested; regex-only fallback must still pass the demo.
- Git: `git` CLI first (clone, format-patch). `git2` (libgit2) is optional stretch — it adds native build pain on Windows. Do not block submission on it.
- Scan: `walkdir` + `ignore` (.gitignore-aware). JSON/YAML: `serde` + `serde_json` + `serde_yaml`.
- Templates: embedded template files (build-time include) or `tera` if variables get complex. Simple templates first; `tera` stretch.
- Errors/logs: `anyhow`/`thiserror`, `tracing`. Colours/progress: `owo-colors` + `indicatif`.
- Every command: human output + `--json` for CI. Colours off when not a terminal.
- Tests: `cargo test`, `assert_cmd` integration tests, golden files for doctor/report/rules.

### 3.2 Dashboard — Rust, last priority
- `ratatui` + `crossterm`. Panels: health, QEMU, port status, builds, quick actions.
- Cut from demo if unfinished. Terminal/HTML reports carry v1. A broken TUI hurts Design score.

### 3.3 QNX target code — C (the proof)
Built ONLY with `qcc` for QNX 8.0 (`-Vgcc_ntox86_64` or `-Vgcc_ntoaarch64le`). Host gcc never counts.
- `libqnxcompat` (C): ONLY missing pieces with QNX tests — timerfd-style (`timer_create`+pulse), signalfd-style, memfd-style (`shm_open`). QNX already ships `-lepoll`/`-leventfd`; do NOT rebuild epoll/eventfd as the headline. Each helper needs a test binary passing on QNX/QEMU.
- Workloads/templates (C): hello, `resmgr` demo (`resmgr_attach`), service (slog2), trace workload (`TraceEvent`, `ThreadCtl`).
- Proof port: upstream source + one-patch-per-fix QNX patches.

### 3.4 Build + QEMU + hardware path
- `port` pipeline: clone → detect CMake/Meson/Autotools/Make → generate QNX toolchain file → qcc build → parse errors (`regex`) → apply rules (AST-aware where tested) → rebuild loop (max rounds set) → QEMU via `mkqnximage` → deploy (`scp`) → run tests (`ssh`, capture exit code) → patches (`git format-patch`) + report (MD/HTML/JSON) + PR draft.
- Rules DB: versioned YAML (`rules/*.yaml`), each rule with pattern, fix, source link, test case. Start 12–15 verified. "37 rules" is a target count, not a claim, until tested.
- QEMU: `qemu-system-x86_64` / `qemu-system-aarch64`, correct virt flags, virtio-net, SSH forward (host 2222 → target 22), KVM if present else TCG (report honestly). Poll SSH until ready; timeout with clear error.
- `doctor` checks: CPU/RAM/disk, `/dev/kvm`, QEMU version, `$QNX_TARGET/$QNX_HOST`, `qcc` version, licence folder, `mkifs`, `ssh/scp/git/make/cmake`, network.
- Perf: parallel builds with `-j`, streaming logs to file (UI shows tail), Rust parser handles big traces/logs, pinned versions in every report.

## 4. Module -> stack map

| Module | Rust host | C/QNX target | QEMU/qcc |
|---|---|---|---|
| doctor | ✅ core | — | checks only |
| scaffold | ✅ templates | ✅ template code | ✅ scripts |
| port ⭐ | ✅ loop, git, report | ✅ proof port | ✅ build + QEMU tests |
| migrate | ✅ scanner + tree-sitter | — | — |
| analyze | ✅ + tree-sitter/regex | — | — |
| qemu | ✅ lifecycle | — | ✅ mkqnximage, ssh |
| trace | ✅ wrapper + summary | ✅ C workload | ✅ tracelogger |
| dashboard | ✅ ratatui (last) | — | reads state |
| libqnxcompat | used by port | ✅ C library + tests | ✅ qcc + QEMU |

## 5. Repo shape — lean first, split later

Pasted spec lists 6 crates + workloads + templates. Keep the shape, but build in this order so each step runs:

```
qnx-foundry/
  Cargo.toml                  # workspace root (submit core first)
  crates/foundry-cli/         # binary: main + commands (doctor, qemu, port first)
  crates/foundry-core/        # config, qcc/qemu/ssh/git wrappers, report
  crates/foundry-port/        # detector, toolchain, builder, rules, patcher, verifier
  crates/foundry-analyze/     # buildfile + slog2 (add when port core works)
  crates/foundry-migrate/     # 7.x→8.0 scanner (add when port core works)
  crates/foundry-dashboard/   # ratatui TUI (last)
  libqnxcompat/               # C + qcc Makefile + tests
  workloads/                  # C hello/resmgr/trace programs
  templates/                  # app/service/resmgr/port (+ bsp roadmap)
  rules/*.yaml                # fix rules with tests
  examples/proof-port/        # patches, logs, reports
  rust-toolchain.toml, LICENSE (Apache 2.0), README.md
```

## 6. Corrections kept from earlier research (still apply)

1. One project = at most ONE bonus. Target Best Codelab. Max = Grand/Category + 1 bonus. No $21,000 stack.
2. Trace lane is saturated (11+ tools). `trace` = thin wrapper only.
3. Auto-porter lane is crowded (6+). Win with QEMU test proof + patches/PR, inside the platform.
4. QNX OSS is ~2,500+ packages, not "non-existent". Gap = specific libs + upstream CI verification (QNX's own words, Nov 2026).
5. epoll/eventfd already in QNX (`-lepoll`/`-leventfd`). Shim = missing pieces only.
6. spdlog/library demo = target until a small test suite passes on QNX/QEMU. Verify on oss.qnx.com first.

## 7. Build order (submission core first)

1. Base proof: SDP 8.0 + QEMU boot + `qcc` hello-world on QNX. Gate: stop and fix if this fails.
2. Rust skeleton: `doctor` + `qemu boot/deploy/test`.
3. `port` on ONE verified small library: toolchain, 12–15 tested rules, QEMU tests, patches + report.
4. Freeze submission: README (works-today vs roadmap), codelab, <3 min video, Devpost (Category 4).
5. Stretch in order: scaffold polish → analyze/migrate (tree-sitter) → trace wrapper → libqnxcompat helpers → dashboard.
6. Roadmap story: try `cargo build --target x86_64-pc-qnx` hello example; claim only if it runs on QNX.

## 8. Open decisions

- [ ] Fresh-name check passed? (`qnx-foundry` GitHub + Devpost)
- [ ] SDP 8.0 + QEMU + qcc hello-world today? Owner: ______
- [ ] Proof library shortlist (2–3, oss.qnx.com check)? Owner: ______
- [ ] Approve Rust+C stack here? Then code architecture file-by-file is next.
