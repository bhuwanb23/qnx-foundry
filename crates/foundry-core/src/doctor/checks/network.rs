//! Category 9: network (checks 38-39).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use std::time::Duration;

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::check;

/// Category 9: network (checks 38-39).
pub async fn network(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    if !host.network {
        for (id, name, category, severity) in [
            (
                38,
                "QNX licence server is reachable",
                Category::Network,
                Severity::Recommended,
            ),
            (
                39,
                "GitHub is reachable",
                Category::Network,
                Severity::Optional,
            ),
        ] {
            out.push(check(id, name, category, severity).skip("network checks were turned off"));
        }
        return out;
    }

    let timeout = Duration::from_secs(3);
    let licence_started = std::time::Instant::now();
    let reachable = host.tcp_reachable("licensing.qnx.com", 443, timeout).await
        || host.tcp_reachable("qnx.com", 443, timeout).await;
    let name = "QNX licence server is reachable";
    let result = if reachable {
        check(38, name, Category::Network, Severity::Recommended).pass("TCP 443 answered")
    } else {
        check(38, name, Category::Network, Severity::Recommended).warn(
            "The QNX licence server did not answer within 3s",
            "qcc may fail to start when it cannot reach the licence server.",
            "Check the network or firewall; corporate networks must allow outbound reach to QNX.",
        )
    };
    out.push(result.took(licence_started));

    let name = "GitHub is reachable";
    let github_started = std::time::Instant::now();
    let github = host.tcp_reachable("github.com", 443, timeout).await;
    let result = if github {
        check(39, name, Category::Network, Severity::Optional).pass("TCP 443 answered")
    } else {
        check(39, name, Category::Network, Severity::Optional).info(
            "GitHub is not reachable; foundry port cannot clone (expected in air-gapped setups)",
        )
    };
    out.push(result.took(github_started));

    out
}
