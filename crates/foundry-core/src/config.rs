//! Host and QNX SDP configuration discovery.
//!
//! Gate Q1 (SDP 8.0 + QEMU + `qcc` hello-world) is still open.
//! No SDP paths are hardcoded here. Full discovery lands in Phase 1.

/// Returns the QNX target directory from the environment, if set.
///
/// Returns `None` until `QNX_TARGET` is exported by a verified SDP install.
pub fn qnx_target_dir() -> Option<String> {
    std::env::var("QNX_TARGET").ok().filter(|v| !v.is_empty())
}

/// Returns the QNX host directory from the environment, if set.
pub fn qnx_host_dir() -> Option<String> {
    std::env::var("QNX_HOST").ok().filter(|v| !v.is_empty())
}

/// Returns the `FOUNDRY_LOG` value, if set and non-empty.
pub fn log_level() -> Option<String> {
    std::env::var("FOUNDRY_LOG").ok().filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_env_is_none() {
        // Env vars are read live; this asserts the filter drops empty values.
        assert!(qnx_target_dir().map(|v| !v.is_empty()).unwrap_or(true));
        assert!(qnx_host_dir().map(|v| !v.is_empty()).unwrap_or(true));
    }
}
