//! Porting engine for QNX Foundry (star feature, Phase 5).
//!
//! Phase 0 skeleton. Later phases add: CMake/Autotools/Meson/Make
//! detection, QNX toolchain file generation, `qcc` build loop,
//! the YAML fix-rule database, AST-aware source patches,
//! QEMU smoke tests, porting reports, and upstream git patches.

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
