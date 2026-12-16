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
//! Only Stage 1 (§5.3: input validation, pre-flight, workspace,
//! progress display) is implemented so far. Stages 2–12 (§5.4–§5.14)
//! exist as typed stubs in [`pipeline`] that stop the run with a clear
//! "not yet implemented" outcome — a stub never looks like a port.

pub mod convergence;
pub mod pipeline;
pub mod preflight;
pub mod progress;
pub mod state;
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
