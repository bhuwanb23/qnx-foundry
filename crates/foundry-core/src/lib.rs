//! Shared core services for QNX Foundry (Phase 1).
//!
//! Six services, each usable without a real QNX environment because the
//! outside world is injected behind a trait:
//!
//! - [`config`] — four-layer configuration (defaults, file, env, flags)
//! - [`compiler`] — `qcc` wrapper, diagnostics parsing, stuck-build detection
//! - [`qemu`] — instance state files, port choice, boot wait, clean shutdown
//! - [`ssh`] — ephemeral SSH/SCP to a local QEMU guest
//! - [`git`] — clone, branch, commit, patch set, PR description
//! - [`report`] — one data model, four renderers (human, Markdown, HTML, JSON)
//!
//! Cross-cutting: [`logging`], [`paths`], [`proc`].

pub mod buildsys;
pub mod compiler;
pub mod config;
pub mod diagnostics;
pub mod doctor;
pub mod git;
pub mod guest;
pub mod logging;
pub mod paths;
pub mod proc;
pub mod qemu;
pub mod report;
pub mod scaffold;
pub mod sdp;
pub mod ssh;
pub mod trace;

#[doc(hidden)]
pub mod testing;

/// Crate name, used in `--version` output and reports.
pub const CRATE_NAME: &str = "foundry-core";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-core");
    }
}
