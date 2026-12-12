# Security policy

QNX runs in safety-critical systems (automotive, medical). Security reports
are first-class here.

## Supported versions

| Version | Supported |
|---|---|
| 0.1.x (Phase 0 skeleton) | Yes — fixes only; no feature guarantees yet |
| Older | No |

## Report a vulnerability

Please report privately. Do not open a public issue.

- Email: bhuwanseervi4567@gmail.com (replace with a monitored security
  inbox before public release)
- Subject: `[qnx-foundry security] <short summary>`

Include: affected version/commit, steps to reproduce or proof of concept,
impact, and any suggested fix. You should get an acknowledgement within
72 hours. Fixes are released as patch versions; coordinated disclosure
follows once a fix is available.

Note: this project runs QEMU instances and invokes host tools (`qcc`,
`ssh`, `scp`). Treat project inputs (paths, config files, templates) as
untrusted until validated; `foundry doctor` reports host risk, it does
not remove it.
