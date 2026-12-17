# Codelab — Port a Linux Library to QNX 8.0 in 5 Minutes

Goal: take a Linux C/C++ library (we use **spdlog** as the running
example), run it through `foundry port`, and end with a tree that
builds for QNX 8.0 plus an upstream-ready patch set.

Steps marked **[CLI only]** work on any host with the Rust
toolchain (Windows included). Steps marked **[SDP]** need a
Linux/macOS host with a licensed QNX SDP 8.0 installed — those
exact steps are collected in the
[SDP verification runbook](testing/sdp-verification-runbook.md).

## 0. Prerequisites

```sh
git clone https://github.com/bhuwanb23/qnx-foundry.git
cd qnx-foundry
cargo build --workspace --locked
```

## 1. Check the host [CLI only]

`doctor` tells you exactly what is missing before you start:

```console
$ ./target/debug/foundry doctor --offline
foundry doctor — 39 checks
…
❌ QNX FOUNDRY — ENVIRONMENT NOT READY
1 passed · 10 failed · 1 warned · 23 skipped
exit 2
```

On an SDP host you want `READY` (exit 0). `PARTIAL` (exit 1) is
workable for the offline steps below; the failing checks name the
exact fix (`--fix` applies the automatable ones).

## 2. Scaffold the porting workspace [CLI only]

```console
$ ./target/debug/foundry scaffold port spdlog-port --no-git
Created port project at ./spdlog-port
Template version: 0.1.0 (foundry 0.1.0)

Files:
  CMakeLists.txt               CMake build configuration (QNX toolchain wired)
  cmake/toolchain-qnx.cmake    QNX CMake toolchain file
  PORTING.md                   Porting notes / build-system mapping
  …
```

Copy (or clone) the upstream sources into `spdlog-port/`. If you
hit a snag, `foundry doctor` is the first stop, not a search
engine.

## 3. Run the porter [SDP]

The porter builds with `qcc`, matches every error against the
37-rule database ([rules catalog](rules-database.md)), patches,
rebuilds, and iterates to convergence:

```console
$ ./target/debug/foundry port ./spdlog-port --fix-strategy patch --yes
… (build → match → patch → rebuild iterations) …
Verdict: FULLY PORTED          # or PARTIALLY PORTED (exit 3)
```

What it produces in the workspace clone:

- patched sources, committed per iteration on branch `qnx-port`
  (`[qnx-port]` commits — one per iteration, `git am`-clean);
- `port-report.md` / `.html` / `.json` — what broke, which rules
  fired, what remains manual;
- a PR description draft for upstreaming the fixes.

No `--yes`? The porter asks before applying each batch — same
result, more prompts. `--fix-strategy shim` instead links
`libqnxcompat` shims where a rule has one (rules † in the
catalog) and patches the rest.

**Offline equivalent** (no SDP): the matcher/patcher half is
exercised end-to-end against the committed 37-violation fixture
in the test suite (`IT-PORT-001/002`, `IT-SCENARIO-002`) — the
loop above is the only part that needs `qcc`.

## 4. Verify the result [CLI only]

The patched tree should scan clean as a QNX 8.0 codebase:

```console
$ ./target/debug/foundry migrate ./spdlog-port --ci
exit 0        # CLEAN: the porter introduced no QNX 7.x patterns
```

(For contrast, the intentionally-broken QNX 7 fixture exits 2:
`foundry migrate tests/fixtures/qnx7-fixture --ci`.)

If the port produced an image buildfile, lint it too:

```console
$ ./target/debug/foundry analyze buildfile <buildfile> --ci
exit 0        # CLEAN
```

## 5. Boot, deploy, smoke-test [SDP]

```console
$ ./target/debug/foundry qemu boot --image ~/images/qnx800.qcow2
$ ./target/debug/foundry qemu deploy <binary-from-step-3>
$ ./target/debug/foundry qemu test <binary-from-step-3>
PASS
$ ./target/debug/foundry qemu stop
```

## 6. Go upstream

The port branch is `git am`-ready: squash or cherry-pick the
`[qnx-port]` commits and attach the generated PR description.
Rules that misfired on your library are exactly what
[the catalog](rules-database.md#adding-a-rule) is for — new
rules land with a fixture plant and coverage in the same change.

## Where to go next

- [Rules database](rules-database.md) — every trigger and fix
- [Integration test registry](testing/integration-test-registry.md) — what is verified, where
- [SDP verification runbook](testing/sdp-verification-runbook.md) — the full SDP-host pass, step by step
- `foundry dashboard` — the same loop in one live TUI (needs a TTY)
