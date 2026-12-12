---
name: New Fix Rule
about: Propose a porting fix rule for the rules database (rules/)
title: "rule: "
labels: ["fix-rule"]
---

## Error pattern

<!-- Exact compiler/linker error text a Linux-to-QNX port hits. -->

## Root cause

<!-- Why it happens on QNX 8.0 (missing header/API, define, link flag...). -->

## Proposed fix

<!-- Patch sketch or shim. Prefer upstreamable fixes. Link sources. -->

## Example project

<!-- Upstream project + version where this error appears. -->

## Proof plan

- [ ] Rule added as YAML in `rules/` with test case
- [ ] Builds clean with `qcc`
- [ ] QEMU test run passes (paste exit code and counts)
- [ ] Upstream patch/PR prepared where sensible
