//! Porting engine for QNX Foundry — `foundry port`, the star feature
//! (Phase 5, design in `docs/plan/phase_5.md`).
//!
//! `foundry port` takes a Linux C/C++ project — given nothing more than
//! a Git URL — and attempts to make it compile, link, and run on QNX 8.0
//! without manual intervention, documenting every decision it makes.
//! Two differentiators separate it from regex patchers and checklist
//! generators: AST-level patching via tree-sitter (Stage 8, §5.10) and
//! libqnxcompat shim mode (§5.10.7), which keeps the diff from upstream
//! minimal so ports can become upstream PRs.
//!
//! ## Design goals (§5.1.4)
//!
//! - **High success rate on common projects** — the 37-rule database
//!   (§5.9, §5.15) must cover the issues real Linux projects hit.
//! - **Transparency** — every rule fired, file patched, and change made
//!   is recorded in [`PortState`], the object the final report (§5.14)
//!   is generated from.
//! - **Safety** — the original source is never modified; all changes
//!   happen on a git branch and are fully reversible.
//! - **Upstream-friendliness** — the output is the starting point for
//!   an upstream PR, not just a working local port.
//! - **Graceful degradation** — a port that cannot complete produces a
//!   partial report naming exactly where it got stuck (§5.2.1).
//!
//! ## What the pipeline does NOT do (§5.1.5)
//!
//! - Projects requiring Linux kernel interfaces (`/proc`, `/sys`,
//!   netlink, eBPF, `io_uring`).
//! - GUI applications (Qt, GTK, …) — QNX Qt support needs separate setup.
//! - Rust or Go projects — only C and C++ (what `qcc` targets).
//! - Python C extensions — they need a Python interpreter port first.
//! - Runtime correctness guarantees — the pipeline guarantees
//!   compilation and a basic smoke test; behavioral testing stays with
//!   the developer.
//!
//! ## Status
//!
//! Stages 1–10 are implemented: validation/pre-flight (§5.3), clone
//! (§5.4), build-system detection (§5.5), toolchain generation
//! (§5.6), streamed initial build (§5.7), diagnostic extraction
//! (§5.8), the 37-rule matcher (§5.9), the patcher (§5.10), the
//! auto-fix loop with convergence (§5.11), and QEMU deployment
//! (§5.12). Stages 11–12 (§5.13–§5.14) are typed stubs in
//! [`pipeline`] that stop the run with a clear "not yet
//! implemented" outcome — a stub never looks like a port.
//!
//! The §5.10 patcher is a pure-Rust structure-aware engine behind
//! the [`patch::FixEngine`] trait (tree-sitter needs a host C
//! compiler; it can replace the engine later without touching
//! rules or pipeline). Pre-build source fixes (§5.6.6) are recorded
//! in [`PortState`] and applied by Stage 8; Stage 4 itself edits no
//! source files.

pub mod build;
pub mod clone;
pub mod convergence;
pub mod deploy;
pub mod jobstate;
pub mod smoke;
pub mod report;
pub mod rule_stats;
pub mod detect;
pub mod diagnostics;
pub mod patch;
pub mod pipeline;
pub mod preflight;
pub mod progress;
pub mod rules;
pub mod state;
pub mod toolchain;
pub mod validate;
pub mod workspace;

pub use state::{FixStrategy, PortOptions, PortState, Verdict};

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-port";

/// Target number of fix rules. A target count, not a claim:
/// a rule counts only after a tested fix on QNX/QEMU.
pub const TARGET_RULE_COUNT: usize = 37;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-port");
        assert_eq!(TARGET_RULE_COUNT, 37);
    }
}
