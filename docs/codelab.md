# Codelab — Port spdlog to QNX 8.0 in 5 Minutes with QNX Foundry

Take **spdlog** — the widely used C++ logging library — and port it to
QNX 8.0 with one command. You will end with a tree that builds for QNX, a
report of every fix applied, and a patch set ready to offer upstream.

> [!NOTE]
> **Time:** about 5 minutes of commands on a prepared host (SDP installed,
> QEMU image ready). First-time SDP setup takes longer — see the
> [README's build section](../README.md#build-instructions) and
> [dev-environment.md](dev-environment.md). Steps that genuinely need
> QNX hardware behaviour are marked **[SDP host]**; expected outputs for
> those steps are labeled as such. Everything else is verified on any
> host, including Windows.

## Prerequisites

- QNX SDP 8.0 installed, with `QNX_HOST` and `QNX_TARGET` set
  (`foundry doctor` checks this — Step 1).
- The `foundry` binary: build from source or grab a release binary
  ([README → Build instructions](../README.md#build-instructions)).
- QEMU (`qemu-system-x86_64` or `qemu-system-aarch64`) on `PATH`.
- A bootable QNX 8.0 image (`.qcow2` or `.ifs`). The QNX Everywhere
  non-commercial programme includes reference images.
- Internet access (to clone spdlog), and `git`.

> [!IMPORTANT]
> No QNX image yet? You can still do Steps 1, 3 (needs the SDP, not an
> image), 4, and 5. Step 2 (boot) and Step 6 (run on QNX) need QEMU plus
> an image.

## Step 1 — Verify your environment

**Goal:** know before you start whether this host can build for QNX.

```bash
foundry doctor
```

Expected output on a correctly set up SDP host (abridged):

```text
foundry doctor — 39 checks

Environment Variables
  ✅ QNX_HOST is set  …
  ✅ QNX_TARGET is set  …
  …
║ ✅ QNX FOUNDRY — ENVIRONMENT READY ║
…
39 passed · 0 failed · 0 warned · 0 skipped
```

Exit code `0`. The 39 checks run in 9 groups concurrently (host, SDP,
compiler, QEMU, licences, …) and finish in a few seconds.

> [!WARNING]
> `PARTIAL` (exit `1`) or `NOT READY` (exit `2`)? Each failing check
> names its remedy. `foundry doctor --fix` applies the automatable
> repairs (paths, rustup targets):
>
> ```bash
> foundry doctor --fix --yes
> ```
>
> On a host without an SDP you will see the `NOT READY` verdict with
> exit `2` — that is doctor doing its job, not crashing.

## Step 2 — Boot a QNX 8.0 instance

**Goal:** a running guest the porter can deploy to (used in Step 3's
smoke test and Step 6). **[SDP host]**

First, a dry run — works on any host, prints the exact QEMU command
line without booting:

```bash
foundry qemu boot spdlog-demo --image ~/images/qnx800.qcow2 --dry-run
```

Verified output (accelerator varies by host OS — `kvm` on Linux):

```text
qemu-system-x86_64 -name foundry-spdlog-demo -machine q35 -cpu max -accel whpx -m 512M -drive 'file=~/images/qnx800.qcow2,format=raw,if=virtio' -netdev 'user,id=net0,hostfwd=tcp:127.0.0.1:10022-:22' -device 'virtio-net-pci,netdev=net0' -serial 'mon:stdio' -qmp 'tcp:127.0.0.1:10222,server=on,wait=off' -display none -usb -device usb-tablet
```

Now boot for real:

```bash
foundry qemu boot spdlog-demo --image ~/images/qnx800.qcow2
foundry qemu status
```

Expected (abridged): the manager detects the architecture from the
image, allocates free SSH/QMP ports, polls SSH with backoff until the
guest answers, writes the instance state file, and `status` then shows
`spdlog-demo` as `READY` on SSH port `10022`.

**What just happened:** port allocation is test-bind-then-release (no
fixed-port collisions), memory defaults to 512 MiB (`--memory` to
change, minimum 256), and every transition is recorded in
`<state-dir>/qnx-foundry/instances/spdlog-demo.json` — the same file
`trace`, `port`, and the dashboard read later.

## Step 3 — Port spdlog

**Goal:** the whole port — clone, build, fix, rebuild — in one command.
**[SDP host]**

For reproducibility, pin a known spdlog tag instead of floating on
HEAD (the exact rules that fire vary slightly by version):

```bash
git clone --depth 1 --branch v1.14.5 https://github.com/gabime/spdlog ~/spdlog
foundry port ~/spdlog --yes
```

(Or skip the manual clone: `foundry port https://github.com/gabime/spdlog`
clones HEAD into its own workspace. `--yes` means "start fresh without
prompting"; without it the porter asks before reusing a workspace.)

Expected output on an SDP host (abridged to stage lines — progress
rendering/spinners vary; stage names and order are the pipeline's):

```text
Stage 1/12 · Validating Input        ✅
Stage 2/12 · Cloning                 ✅ workspace: …/qnx-foundry/workspaces/spdlog-<hash>
Stage 3/12 · Detecting Build System  ✅ CMake (high confidence)
Stage 4/12 · Configuring Toolchain   ✅ QNX 8.0 toolchain file generated
Stage 5/12 · Building                ❌ failed — Linux-isms in the sources (expected)
Stage 6/12 · Analyzing Errors        parsed diagnostics
Stage 7/12 · Matching Rules          QNX-PORT-001, QNX-PORT-002, … (see docs/RULES.md)
Stage 8/12 · Applying Fixes          committed per iteration on branch qnx-port
Stage 9/12 · Rebuilding              ✅ converged
Stage 10/12 · Deploying to QEMU      ✅ (skipped with --no-qemu)
Stage 11/12 · Smoke Testing          ✅ PASS
Stage 12/12 · Generating Report      report/ written
Verdict: PORTED
```

**What just happened:** the initial `qcc` build fails — correctly,
because spdlog's CMake build assumes glibc `-lpthread`, GNU feature
macros, and friends. Each diagnostic is fingerprinted and matched
against the [37-rule database](RULES.md); the patcher applies the
fixes (token-aware edits, guard-aware: nothing inside
`#ifdef __linux__` branches is touched), commits them one iteration at
a time, and rebuilds until the error set stops shrinking. A regression
(new errors introduced) reverts the offending iteration automatically.
spdlog is mostly portable C++, so expect a small fix set — link flags
and feature-define issues rather than API surgery. If the pipeline
stops early (exit `3`), the report's remaining-issues list tells you
what it could not fix.

> [!NOTE]
> Prefer leaving call sites untouched? `foundry port ~/spdlog --fix-strategy shim`
> satisfies missing APIs via `libqnxcompat` where a rule has a shim
> variant (marked † in [RULES.md](RULES.md)).

## Step 4 — Inspect the port report

**Goal:** see exactly what changed, per rule. **[SDP host]**

The porter prints the workspace path; the artifacts live in the
clone's `report/` directory inside it:

```bash
cd <workspace>/spdlog-<hash>          # path printed by the porter in Stage 2
ls report/
cat report/port-report.md
```

Expected contents:

```text
port-report.html   port-report.json   port-report.md   pr-description.md
```

The Markdown report carries the verdict, rules applied (ID, strategy,
files touched), iteration history, anything suppressed by
`__linux__` guards, remaining issues, and libqnxcompat guidance.
`port-report.json` is the same data for tooling; `pr-description.md`
is a ready-to-paste upstream PR body explaining the QNX changes.

**What just happened:** four renderings of one report model — terminal
(summary), Markdown/HTML (humans), JSON (CI). The PR description is
generated, not templated boilerplate: it lists the actual rules that
fired on this codebase.

## Step 5 — Apply the patches

**Goal:** turn the porter's iteration commits into a patch set anyone
can apply. (Works on any host once Step 3 has run.)

```bash
cd <workspace>/spdlog-<hash>
git log --oneline
```

Expected shape (commit count depends on iterations/fixes):

```text
<sha> [qnx-port] Iteration 2: …
<sha> [qnx-port] Iteration 1: applied QNX-PORT-001, QNX-PORT-002, …
<sha> Initial clone
```

```bash
mkdir -p ~/spdlog-qnx-patches
git format-patch <initial-clone-sha>..HEAD -o ~/spdlog-qnx-patches
ls ~/spdlog-qnx-patches
```

**What just happened:** the porter works on a dedicated `qnx-port`
branch with one commit per convergence iteration, so the patch set is
a clean, reviewable series — `git am` applies it onto pristine spdlog
exactly as the integration test IT-PORT-006 verifies against the
fixture. These patches *are* the deliverable: native-QNX fixes that
keep working on Linux (that's what `upstream_friendly` means in the
rule database).

## Step 6 — Verify on QNX

**Goal:** run the ported artifact on the guest from Step 2. **[SDP host]**

```bash
foundry qemu shell spdlog-demo
```

You are now inside the QNX guest (note the target prompt). The porter
deployed its smoke-test binary during Stage 11 — the report records
its guest path; run it:

```text
# on the guest:
<smoke-test-binary> --help
```

> [!TIP]
> On the host, the same check without an interactive shell:
>
> ```bash
> foundry qemu test spdlog-demo <host-path-to-smoke-binary>
> # PASS (exit 0)
> ```

Back on the host, stop the instance when done:

```bash
foundry qemu stop spdlog-demo
```

**What just happened:** `qemu test` deploys over SCP, executes over
SSH, and maps the guest exit code to PASS/FAIL — the same verdict the
pipeline's smoke stage used. `stop` asks QEMU to power down over QMP
first, escalating only if the guest ignores it, and rewrites the state
file to `STOPPED`.

## Step 7 — Contribute back

**Goal:** make the port useful to everyone after you. (No command —
three actions.)

1. **Submit the patches upstream.** Open a PR on the spdlog repository
   using `pr-description.md`, attaching the `git format-patch` series
   from Step 5. spdlog with native QNX 8.0 support benefits the whole
   QNX community — the kind of upstream adoption the QNX Everywhere
   programme exists to encourage.
2. **Share the report.** `report/port-report.html` is a single
   self-contained file — post it in the QNX developer forums or link
   it from your write-up.
3. **Gate your own dependencies in CI.** The exit codes are the
   contract; gating a repo on its QNX-portability takes one step:

```yaml
- name: QNX migration gate
  run: |
    foundry migrate ./src --ci        # 0 clean · 2 breaking present
    foundry doctor --json > doctor.json  # assert verdict in the next step
```

## Appendix — troubleshooting

**"Build failed with errors the porter didn't fix."** Upstream moved;
spdlog (or your library) may have gained a Linux-ism the database
doesn't know yet. Check the report's remaining-issues section,
confirm the error is genuinely new, and file an issue with the
diagnostic text — [RULES.md](RULES.md#adding-a-rule) walks through
landing it as a rule with fixture + test.

**"QEMU boot times out."** Usual causes: wrong image path (dry-run in
Step 2 shows what would launch), QEMU not installed, or a slow image
under emulation without acceleration. Raise the wait with
`--timeout 120`; on Linux, ensure KVM is available (`qemu boot` falls
back to TCG, `--no-kvm` forces it).

**"Smoke test returned FAIL."** The binary ran on QNX but exited
non-zero (deploy/connect failures are exits `2`/`3` — different
verdicts, see the reference). Open `foundry qemu shell spdlog-demo`
and run the binary by hand to see its output; `--capture-output` on
`qemu test` records guest stdout/stderr into the result.

**"I don't have a QNX image."** The QNX Everywhere programme provides
non-commercial SDP 8.0 licences including reference images (see
qnx.com). Until then, Steps 1, 4, 5 and the offline legs of Step 3
(marker/patcher verified by IT-PORT-001/002 against the planted
fixture) still work — the
[SDP verification runbook](testing/sdp-verification-runbook.md)
collects exactly what to run once you have a licensed host.

## Where to go next

- [Rules database](RULES.md) — every trigger, strategy, and fix
- [Architecture](ARCHITECTURE.md) — pipeline, state files, design decisions
- [Integration test registry](testing/integration-test-registry.md) — what is verified, where
- [SDP verification runbook](testing/sdp-verification-runbook.md) — the full SDP-host pass
- `foundry dashboard` — Steps 1–6 state in one live TUI (needs a TTY)
