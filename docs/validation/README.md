# Phase 16 validation evidence

Host-factored, honest evidence for the Phase 16 hardening pass.
Everything here was produced on a Windows host with network access
but **no QNX SDP/`qcc`, no QEMU image, no C compiler, and no TTY** —
items needing those are labelled SKIP with runbook protocols, never
claimed as run.

| Document | Contents |
|---|---|
| [triage.md](triage.md) | §16.0 visibility×severity ordering, regression contract, trial-findings appendix |
| [spdlog.md](spdlog.md) / [spdlog.json](spdlog.json) | §16.1 trial: gabime/spdlog |
| [libuv.md](libuv.md) / [libuv.json](libuv.json) | §16.1 trial: libuv/libuv |
| [nlohmann-json.md](nlohmann-json.md) / [nlohmann-json.json](nlohmann-json.json) | §16.1 trial: nlohmann/json (CLEAN-verdict proving case) |
| [abseil.md](abseil.md) / [abseil.json](abseil.json) | §16.1 trial: abseil/abseil-cpp |
| [mosquitto.md](mosquitto.md) / [mosquitto.json](mosquitto.json) | §16.1 trial: eclipse-mosquitto/mosquitto |
| [libqnxcompat-runtime.md](libqnxcompat-runtime.md) | §16.2 runtime suite protocol (authored; execution SKIP-gated to SDP host) |
| [gif-shotlists.md](gif-shotlists.md) | §16.6 gated GIF shot-lists (libuv port, live dashboard) |

Trials were produced by the offline harness
`crates/foundry-port/examples/validate_library.rs`: detection +
matcher + patcher on diagnostics harvested from real sources.
**Stages 3–4 (qcc compile, QEMU run) are SKIP-labeled in every
report** and specified as exact procedures in
`docs/testing/sdp-verification-runbook.md`.
