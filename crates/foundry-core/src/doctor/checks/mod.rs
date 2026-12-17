//! The 39 checks of `foundry doctor`, split by group (Phase 2.10).
//!
//! Each check reads facts from [`Host`] and returns one [`CheckResult`].
//! Order and grouping follow `docs/plan/phase_2.md`; the orchestrator in
//! [`super`] handles skipping and timing.

pub use compiler::compiler;
pub use environment::environment;
pub use host_tools::host_tools;
pub use network::network;
pub use qemu::qemu;
pub use resources::resources;
pub use rust_env::rust;
pub use sdp::sdp;
pub use utilities::utilities;

mod common;
mod compiler;
mod environment;
mod host_tools;
mod network;
pub mod qemu;
mod resources;
mod rust_env;
mod sdp;
mod utilities;

/// QNX headers that every SDP 8.0 sysroot has.
pub const QNX_HEADERS: [&str; 4] = ["sys/neutrino.h", "sys/slog2.h", "hw/inout.h", "sys/iomsg.h"];

/// Libraries checked per architecture.
pub const QNX_LIBS: [&str; 3] = ["libc.so", "libsocket.so", "libm.so"];
