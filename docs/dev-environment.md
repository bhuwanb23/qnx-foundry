# Developer environment — QNX Foundry

Goal: from a clean machine to `cargo build` green and `foundry doctor`
explaining what is still missing, in under 30 minutes.

Audience: the developer, judges who build it themselves, and future
QNX community contributors.

## Host operating system support

| Host OS | Support |
|---|---|
| Linux (Ubuntu 22.04+, Fedora 38+) | Full — primary development target |
| macOS (13+, Apple Silicon and Intel) | Full, with Homebrew notes below |
| Windows | **Not supported for QNX work.** QNX SDP 8.0 is Linux/macOS only. The Rust host skeleton can be type-checked on Windows with `cargo check`, but `qcc`, QEMU QNX images, and linking the MSVC host build need extra setup. Use Linux/macOS (or WSL2/VM) for real development. |

## Required software (install in this order)

### 1. Foundational tools

- **Git** 2.40 or newer.
- **Host C compiler** (GCC or Clang). Needed later for `tree-sitter` FFI.
  Phase 0 does not need it yet (pure-Rust deps only), but install it now:
  - Ubuntu: `sudo apt install build-essential pkg-config`
  - Fedora: `sudo dnf install gcc pkgconf`
  - macOS: `xcode-select --install`
- **libgit2 development headers** (needed later for the `git2` crate):
  - Ubuntu: `sudo apt install libgit2-dev`
  - Fedora: `sudo dnf install libgit2-devel`
  - macOS: `brew install libgit2`
- **OpenSSH client** (for QEMU guest access): usually preinstalled.

### 2. Rust toolchain

- Install [rustup](https://rustup.rs), then:
  `rustup toolchain install 1.94.0` (version is pinned in
  `rust-toolchain.toml`; rustup picks it up automatically in this repo).
- Components `rustfmt` and `clippy` come from the toolchain file.
- QNX cross targets (Tier 3: may not work, roadmap only until tested):
  `rustup target add x86_64-pc-qnx aarch64-unknown-qnx`

### 3. QNX SDP 8.0

- Download SDP 8.0 from BlackBerry (free **QNX Everywhere** account).
- Install it, then source its environment in every new shell. The exact
  script name depends on your install; typical:
  `source $QNX_HOST/usr/bin/qnx-env.sh` (or the `qnx-env` script your
  installer prints). Verify with `qcc --version`.
- Place the licence file where the installer says; never commit it
  (`.gitignore` blocks `*.lic`).

### 4. QEMU

- QEMU 7.0 or newer, both system emulators:
  - Ubuntu: `sudo apt install qemu-system-x86 qemu-system-arm`
  - Fedora: `sudo dnf install qemu-system-x86 qemu-system-aarch64`
  - macOS: `brew install qemu`
- Get a QNX 8.0 disk/image for QEMU from your SDP install or QNX docs.
  Never commit images (`.gitignore` blocks `*.qcow2`, `*.img`, `*.ifs`).

### 5. Optional

- `jq` — inspect `--json` output.
- A QNX 8.0 test image (see above).

## Environment variables this project reads

| Variable | Meaning |
|---|---|
| `QNX_HOST` | QNX host tools path (set by SDP env script) |
| `QNX_TARGET` | QNX target sysroot path (set by SDP env script) |
| `QNX_LICENSE` | Path to the QNX licence file |
| `FOUNDRY_CONFIG` | Optional override for the foundry config file location |
| `FOUNDRY_LOG` | Log level override: `error`, `warn`, `info`, `debug`, `trace` |
| `NO_COLOR` | If set, disables colour output (standard convention) |

## Install steps

1. Install system dependencies (section 1 above, per your OS).
2. Install Rust via rustup; confirm `cargo --version`.
3. Install QNX SDP 8.0 (free QNX Everywhere account).
4. Source the QNX environment script; confirm `qcc --version` and that
   `QNX_HOST`/`QNX_TARGET` are non-empty.
5. `rustup target add x86_64-pc-qnx aarch64-unknown-qnx`
6. Clone: `git clone https://github.com/bhuwanb23/qnx-foundry.git`
7. Build and test: `cargo build && cargo test`
8. Run `./target/debug/foundry doctor` (Phase 2; stub until then).

## Troubleshooting (top 5)

1. **`tree-sitter` build fails** — missing host C compiler. Install GCC/Clang (section 1). Note: no Phase 0 crate depends on `tree-sitter` yet, so this appears only from Phase 5.
2. **`git2` build fails** — missing libgit2 headers. Install the dev package (section 1). Also later-phase only.
3. **`QNX_HOST` not set** — QNX environment not sourced. Re-run the SDP env script in this shell.
4. **QNX Rust target not found** — targets not installed. Run `rustup target add x86_64-pc-qnx aarch64-unknown-qnx`. Tier 3 targets may still fail to link; report honestly, do not claim support.
5. **QEMU not found** — not in `PATH`. Install packages above and check `qemu-system-x86_64 --version`.

## Dependency status (honest Phase 1 state)

All crates are pure Rust, so the workspace builds with no C compiler and
no system libraries:

- Phase 0: `anyhow`, `serde`, `serde_json`, `clap` (derive).
- Phase 1 added: `tokio` (process, time, fs, net), `async-trait`, `toml`,
  `dirs`, `regex`, `chrono`, `pulldown-cmark` (html), `tracing`,
  `tracing-subscriber`; dev-dep `tempfile`.

Still not added, with reasons:

- `git2` (libgit2) — needs native headers. The git service uses the `git`
  command line behind a small API, so a libgit2 backend can replace it.
- `tree-sitter` + C/C++ grammars — needs a host C compiler. Phase 5.
- `ratatui`/`crossterm` (Phase 10), `tera` (Phase 3), `reqwest` (only if
  a feature needs the network).
- `assert_cmd`/`predicates` — add with the CLI integration tests that use
  them; the Phase 1 tests call the core API and the real binary directly.

The lockfile is committed; CI runs `cargo audit` on every push.

## What CI does and does not do

CI (GitHub Actions) runs: format check, clippy with warnings as errors,
debug build, release build, tests, docs build, dependency audit.
It does **not** run QNX/`qcc` builds or QEMU tests — those need an SDP
8.0 licence and QNX image on your machine. See `.github/workflows/ci.yml`.
