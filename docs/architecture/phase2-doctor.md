# Phase 2 — `foundry doctor`

Date: 14 Dec 2026. Spec: `docs/plan/phase_2.md`.
Code: `crates/foundry-core/src/doctor/`, `crates/foundry-cli/src/commands/doctor.rs`.

`foundry doctor` answers one question: can this machine build and run QNX 8.0
software? It runs 39 checks in 9 groups, then prints one of three verdicts.

## Command

```bash
foundry doctor              # coloured checklist, details, verdict banner
foundry doctor --json       # one JSON object on stdout, no colour
foundry doctor --offline    # skip the two network checks
foundry doctor --fix        # offer the automatable repairs, ask first
foundry doctor --fix --yes  # apply without asking
```

Exit codes: `0` READY, `1` PARTIAL, `2` NOT READY. CI can gate on them.

## What it checks

| # | Check | Severity |
|---|---|---|
| 1-2 | `QNX_HOST`, `QNX_TARGET` are set | REQUIRED |
| 3-4 | those paths are real directories | REQUIRED |
| 5 | `$QNX_HOST/usr/bin` is in `PATH` | REQUIRED |
| 6 | a QNX licence file exists (`QNX_LICENSE` or `~/.qnx/license/licenses`) | REQUIRED |
| 7 | SDP version is 8.0 | REQUIRED |
| 8 | four key QNX headers exist in the sysroot | REQUIRED |
| 9 | `libc.so`, `libsocket.so`, `libm.so` under `$QNX_TARGET/<arch>/lib/` per target arch | REQUIRED |
| 10 | both `x86_64` and `aarch64le` targets are installed | RECOMMENDED |
| 11-12 | `qcc` exists and `qcc --version` works | REQUIRED |
| 13 | `qcc` compiles a C program for x86_64 | REQUIRED |
| 14 | `qcc` compiles a C program for aarch64le | RECOMMENDED |
| 15 | `q++` at `$QNX_HOST/usr/bin/q++` exits 0 on `--version` | RECOMMENDED |
| 16 | `mkifs`: file exists and answers `--help` or `--version` | RECOMMENDED |
| 17 | `ntox86_64-ar`, `-objdump`, `ntoaarch64le-ar`, `-objdump` all exist | RECOMMENDED |
| 18 | `usemsg` | OPTIONAL |
| 19 | note: `pidin` and other QNX runtime utilities are target-side tools — they run on QNX, not on the host | INFO |
| 20 | `rustc --version` and `cargo --version` both exit 0 | REQUIRED |
| 21 | Rust version ≥ 1.94.0 (minimum pinned in toolchain file) | REQUIRED |
| 22 | `rustup --version` exits 0 | RECOMMENDED |
| 23 | `x86_64-pc-nto-qnx800` in `rustup target list --installed` | RECOMMENDED |
| 24 | `aarch64-unknown-nto-qnx800` in `rustup target list --installed` | RECOMMENDED |
| 25 | clippy and rustfmt in `rustup component list --installed` (one combined line) | OPTIONAL |
| 26 | `qemu-system-x86_64 --version` exits 0 (5s timeout) and version ≥ 7.0 | RECOMMENDED |
| 27 | `qemu-system-aarch64 --version` exits 0 (5s timeout) and version ≥ 7.0 | RECOMMENDED |
| 28 | `/dev/kvm` exists and is readable+writable (Linux only; macOS/Windows INFO) | OPTIONAL |
| 29 | configured image or `~/qnx.img` / `~/.qnx/images/*.img`, size ≥ 10 MB | OPTIONAL |
| 30 | `ssh -V` exits 0 with output on stdout or stderr | RECOMMENDED |
| 31 | `scp` in PATH | RECOMMENDED |
| 32 | `git --version` exits 0 and version ≥ 2.40 | REQUIRED |
| 33 | `cmake --version` exits 0 and version ≥ 3.21 | RECOMMENDED |
| 34 | `make` in PATH | RECOMMENDED |
| 35 | `python3 --version` exits 0 and version ≥ 3.10 (OPTIONAL) | OPTIONAL |
| 36 | free disk space on home volume: >5 GB pass, 2-5 GB warn, <2 GB fail | RECOMMENDED |
| 37 | total RAM (note only, never fail/warn) | OPTIONAL |
| 38 | QNX license server reachable (TCP 443 to `licensing.qnx.com`, hard 3s, no HTTP) | RECOMMENDED |
| 39 | GitHub reachable (TCP 443 to `github.com`, hard 3s, no HTTP) | OPTIONAL |

Spec 2.2 says "32 checks" while sections 2.3-2.11 number 39. The numbering
(1-39) is used because it is what the detail sections define.

## How it runs (spec 2.12)

1. **Layer 1 — sequential:** environment checks (1-6) run first, in order.
2. **Layer 2 — parallel:** the seven middle groups (SDP, compiler, utilities,
   Rust, QEMU, host tools, resources) run together with `tokio::join!`.
3. **Layer 3 — sequential, last:** network checks (38-39) run after all
   others, so a slow timeout never holds up the rest.
4. Results are sorted by id before printing.

Skip logic (`enforce_skips`, spec 2.12.2): when a prerequisite check fails
or is skipped, dependants become `SKIP` with the text
"Skipped — requires `<check name>` to pass first." The map is:

- check 1 fail → skip 3, 4, 5, 7, 8, 9, 10, 11-19
- check 2 fail → skip 4, 8, 9, 10, 13, 14
- check 11 fail → skip 12, 13, 14, 15
- check 20 fail → skip 21, 22, 23, 24, 25
- check 22 fail/skip → skip 23, 24, 25 (via the check 20 chain)

With no QNX at all, 17 checks skip instead of 17 failures.

Terminal output (spec 2.12.3/2.12.4): while checks run, one spinner line
turns on stderr (10 frames, 10 Hz); it clears before the report. Colours:
green pass, red only for a REQUIRED failure, yellow for a RECOMMENDED
failure or any warning, grey skip, blue info. The detail section appears
only when a check failed or warned: bold name, explanation, then the fix
as a numbered list (`1. ...`). With no problems, the detail section is
omitted and only the verdict banner prints.

Verdict:

- any REQUIRED check `FAIL` → `NOT_READY` (exit 2)
- any REQUIRED check `WARN`, or any RECOMMENDED `FAIL`/`WARN` → `PARTIAL` (exit 1)
- an OPTIONAL `FAIL`/`WARN` never changes the verdict (spec 2.14)
- otherwise → `READY` (exit 0)

A REQUIRED `FAIL` gives NOT_READY (for example "no SDP version file
found"); a REQUIRED `WARN` gives PARTIAL, not READY: the tool never
claims a broken setup is fine.

## JSON mode (spec 2.13)

JSON mode turns on with `--json` or with `FOUNDRY_OUTPUT=json`
(`FOUNDRY_OUTPUT_FORMAT=json` also works). In JSON mode the only stdout
text is one JSON object. There is no spinner, no colour, and no other
human text. `--fix` stays off in JSON mode, because it prints human text.

Schema: `tool` (`foundry-doctor`), `version`, `timestamp` (ISO-8601),
`verdict` (`READY` / `PARTIAL` / `NOT_READY`), `summary` (`total`,
`passed`, `failed`, `warned`, `skipped`), `checks[]`, and `environment`.
Each check has `id`, `name`, `category` (the category name, for example
"Environment Variables"), `severity`, `status`, `message`,
`duration_ms`, plus `detail` and `fix` only when it failed or warned.

## CI Integration

Gate on the verdict. `jq -e` exits 0 only when the verdict is `READY`:

```bash
foundry doctor --json | jq -e '.verdict == "READY"'
```

Gate on one check by id (check 13 compiles a C program for x86_64):

```bash
foundry doctor --json | jq -e '.checks[] | select(.id == 13) | .status == "PASS"'
```

Read detected versions for CI metadata:

```bash
foundry doctor --json | jq -r '.environment.qnx_sdp_version'
```

CI (`.github/workflows/ci.yml`, job `doctor`) runs the command on a runner
with no SDP, asserts exit code 2, and validates the JSON shape. That is
the documented "expected failure" mode.

## `--fix`

Automatable today: add `$QNX_HOST/usr/bin` to the shell profile (with a
`.foundry-backup` copy), `rustup target add`, `rustup component add`.
The plan prints first and asks unless `--yes` is given. The fish profile
(`~/.config/fish/config.fish`) gets fish syntax,
`set -gx PATH <dir> $PATH`, not bash `export PATH=...`. `--fix` stays off
in JSON mode and in quiet mode, so it never changes a machine silently.
Everything else, such as installing the SDP or QEMU, prints the exact
command instead.

## Deviations from the spec

1. **One spinner, not one per check.** Checks run in parallel, so per-line
   spinners would need a full terminal UI. A single line spinner runs on
   stderr while checks execute and clears before the report.
2. **Licence host is probed as `licensing.qnx.com` only (Phase 2.11).** The
   exact host qcc contacts is not published, so one host is probed with a
   hard 3-second TCP connect; no fallback is tried, to keep the per-check
   limit at 3s. Check 38 unreachable is WARN with the exact spec text;
   check 39 unreachable is INFO with the exact spec text. `--offline`
   skips both checks.
3. **`duration_ms` is 0 for pure filesystem checks** (they finish in under
   a millisecond) and real for checks that run a command.
4. **Windows `--fix` does not edit `PATH`.** There is no shell profile to
   edit; the command says so instead of guessing.
5. **`--offline` added.** The spec only lists network checks; a flag to
   skip them helps air-gapped runs and tests.

## Proof

- `cargo test -p foundry-core doctor` — 49 tests on Windows (50th is the
  unix-only fish `--fix` test): verdicts, skip chain,
  JSON schema, banner, fix planning, profile backup, version parsing,
  spec 2.12 skip map and line colours, spec 2.14 banner box, OPTIONAL
  verdict rule, plus dedicated suites for checks
  1-6, 7-10, 11-15, 16-19, 20-25, 26-29, 30-35, 36-37, and 38-39.
- `cargo test --workspace` — 186 passed, 1 ignored.
- Manual run on this Windows host: 39 checks, 6s, verdict NOT_READY,
  exit 2, valid JSON. `--fix` smoke with a fake QNX_HOST printed the plan
  and `Nothing was changed.` on answer `n`; no backup file was created.
- CI job `doctor` on Linux: exit 2 and JSON asserted on every push.

### Phase 2.16 Definition of Done — status

Proven locally (Windows host, fake/mock tests): all 39 checks with pass
and fail paths; skip logic (check 1 fail skips 15 dependents); parallel
run under 10s; spinner and colours; detail section only on FAIL/WARN;
all three verdict banners; valid JSON with schema test; exit codes 0/1/2;
CI doctor job; no-network skip and 3s timeout; no-QNX graceful run;
`--fix` prompt, decline, backup, and fish syntax (unit test).

Not proven locally: a machine with real SDP 8.0 where all 39 pass; the
three `jq` patterns (`jq` is not installed here; CI validates JSON with
Python); macOS `sysctl` and Linux `/proc/meminfo` real paths.

## Phase 3 next

Phase 2 done. Move to Phase 3 (`foundry scaffold`).
