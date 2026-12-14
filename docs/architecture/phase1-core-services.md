# Phase 1 — Core Services (what exists, what is proven)

Date: 12 Dec 2026. Code: `crates/foundry-core`. Tests: `cargo test -p foundry-core`.

Six services. Every feature command (Phases 2–10) uses them instead of
calling `qcc`, QEMU, `ssh`, or `git` itself.

## 1. Configuration (`config/`)

- Four layers, later wins: defaults → `config.toml` → `FOUNDRY_*` env → flags.
- `$QNX_HOST`, `$QNX_TARGET`, `$QNX_LICENSE` fill unset values before the
  `FOUNDRY_*` layer, so a sourced SDP environment works with no config file.
- Paths expand `~`, `$VAR`, `${VAR}` against an injectable environment map.
- `validate()` never fails; it returns errors and warnings with a fix for
  each. `foundry config validate` exits 1 when an error exists.
- Unknown keys in the file are rejected, so typos do not pass silently.

## 2. `qcc` wrapper (`compiler.rs`, `buildsys.rs`)

- Target flag: `-Vgcc_ntox86_64` or `-Vgcc_ntoaarch64le`.
- Removes `-lpthread`, `-lrt`, `-ldl`, `-lutil` (already in QNX libc) and
  reports what it removed.
- Parses `file:line:col: error: text` plus linker messages; continuation
  lines stay attached to their message.
- `BuildHistory` reports `Stuck` when sources and error list are unchanged,
  so the Phase 5 loop cannot spin forever.
- Build plans for CMake (with a generated toolchain file), Meson,
  Autotools, Make, and a direct call.

## 3. QEMU manager (`qemu.rs`)

- One JSON state file per named instance: PID, arch, SSH port, image,
  boot time, status `BOOTING` / `READY` / `STOPPED`.
- Writes `BOOTING` before waiting, so a second terminal cannot double-boot.
- Port choice: bind from `qemu.ssh_port` upward, 20 tries.
- Boot wait: probe, then back off 1s / 2s / 4s, give up at 60s and kill.
- Stop: graceful signal, wait up to 15s, then forced kill. Stale state
  files are detected with a liveness check and removed.

## 4. SSH/SCP (`ssh.rs`)

- One connection per command, `StrictHostKeyChecking=no` plus
  `UserKnownHostsFile=/dev/null` (a QEMU guest gets a new host key each boot).
- Refuses any host that is not the local machine.
- Retries only connection failures (exit 255 or timeout); a command that
  ran and failed is never retried.
- Upload verifies the file with `ls -l` and retries once; download checks
  the file exists and is not empty.

## 5. Git (`git.rs`)

- Uses the `git` command line. `git2` would need libgit2 headers, which
  breaks clean builds on hosts without a C toolchain. The API is small, so
  the backend can change later.
- Clone (shallow by default), branch `qnx-port/<date>`, stage exact files,
  commit with author override, merge base, `format-patch` set.
- Detects dirty trees, untracked files, and in-progress merge/rebase and
  refuses to operate on a half-finished repository.

## 6. Reports (`report.rs`)

- Data first: `Report` → `Finding` with id, severity, category, file, line,
  message, suggestion.
- Five severities, four verdicts: `FAILED`, `ACTION REQUIRED`,
  `WARNINGS PRESENT`, `CLEAN`.
- Findings group by id, so one rule that touched 50 files is one entry.
- Four renderers: terminal (colour optional), Markdown, self-contained
  HTML, and a JSON envelope whose first result field is `verdict`.

## Test seams (no QNX needed)

| Real thing | Test double |
|---|---|
| Child process | `testing::ScriptedRunner` (returns prepared output) |
| QEMU process | `VmBackend` trait (fake PID and liveness) |
| SSH readiness | `HealthProbe` trait (fails N times, then ready) |
| Git remote | temporary local repository |

## Proven / not proven

Proven locally (12 Dec 2026, Windows host): `cargo fmt --check`,
`cargo clippy -D warnings`, 130 tests, debug and release builds, docs, and
manual runs of `foundry config init|show|validate` including `--json` and
an environment override.

Not proven yet, by design:

- No `qcc` command was run: no SDP 8.0 on this machine (gate Q1).
- No QEMU boot: the manager was tested only against the fake backend.
- No SSH to a real guest: only command construction and retry rules.
- Autotools `--host` tuple and the Meson cross file need checking against
  a real SDP; both are marked as such in the code.

Do not claim a QNX build or a QEMU run in any report or the video until a
logged run exists.
