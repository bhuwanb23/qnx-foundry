//! Category 9: network (checks 38-39).
//!
//! Phase 2.11: network checks run last because they can be slow on
//! firewalled machines. Each probe is a TCP connect to port 443 with a
//! hard 3-second timeout; no HTTP request is made and no data is sent.
//! `--offline` skips both checks.

use std::time::{Duration, Instant};

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::check;

/// Hard timeout for each network probe (spec 2.11.2).
const TIMEOUT: Duration = Duration::from_secs(3);

/// Host that running `qcc` contacts to validate the QNX license.
const QNX_LICENSE_HOST: &str = "licensing.qnx.com";

/// Category 9: network (checks 38-39).
pub async fn network(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    if !host.network {
        for (id, name, category, severity) in [
            (
                38,
                "QNX license server is reachable",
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

    let name = "QNX license server is reachable";
    let started = Instant::now();
    let reachable = host.tcp_reachable(QNX_LICENSE_HOST, 443, TIMEOUT).await;
    let result = if reachable {
        check(38, name, Category::Network, Severity::Recommended).pass("TCP 443 answered")
    } else {
        check(38, name, Category::Network, Severity::Recommended).warn(
            "QNX license server is unreachable. This may cause qcc to fail when compiling. Check your network connection or firewall. If you are on a corporate network, verify that outbound connections to the QNX license server are allowed.",
            format!("TCP connect to {QNX_LICENSE_HOST}:443 did not succeed within 3s."),
            "Check your network connection or firewall; on a corporate network, allow outbound connections to the QNX license server.",
        )
    };
    out.push(result.took(started));

    let name = "GitHub is reachable";
    let started = Instant::now();
    let reachable = host.tcp_reachable("github.com", 443, TIMEOUT).await;
    let result = if reachable {
        check(39, name, Category::Network, Severity::Optional).pass("TCP 443 answered")
    } else {
        check(39, name, Category::Network, Severity::Optional).info(
            "GitHub is not reachable. The foundry port command requires GitHub access to clone repositories. This may be expected in air-gapped environments.",
        )
    };
    out.push(result.took(started));

    out
}
