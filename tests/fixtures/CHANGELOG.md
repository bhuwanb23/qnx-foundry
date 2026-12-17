# Fixture Library Changelog (§12.11 rule 5)

Keyed by fixture-library version (see `manifest.json`). Every
entry names what was added/changed and why. Checksums for all
files live in `checksums.json` and are verified by IT-FIXTURE-001.

## Version 2 — Phase 12 Part 2

- Added `checksums.json` + this changelog; integrity section in
  `fixture-manifest.md`. No fixture content changed (the Part 2
  test suites — analyze/qemu/trace/dashboard/scenarios — consume
  the version-1 fixtures as-is).

## Version 1 — Phase 12 Part 1 (§12.1)

- `linux-fixture-project/` — CMake project planting all 37 port
  violations (co-located, `#ifdef __linux__`-guarded, header and
  CMake link-line sites) for IT-PORT-001/002/010.
- `partial-fix-fixture/` — shim-strategy violations only
  (rules 5, 6, 8, 9, 13, 15, 16, 19).
- `buildfiles/` — B-warnings (WARNINGS, 4 planted) and C-unsafe
  (UNSAFE 2E/2W/1I); A reuses `demo/foundry-demo.buildfile`.
- `logs/` — A-healthy (500 lines), B-degraded (2000 lines, burst
  at ~80 s), C-critical (450 INFO + 50 CRITICAL procnto).
- `mock-env/` — doctor descriptors A (all-pass), B (partial,
  exactly 8 planted failures), C (not-ready).
- `qnx7-fixture/` — all 59 migrate patterns; `band-{clean,minor,
  moderate,major}/` calibrate effort bands (scores 0/8/15/155).
- `port-detection/{cmake,meson,autotools}-app/` — build-system
  detection minis for IT-PORT-003. During Part 1 validation the
  cmake mini gained `CMakePresets.json` and the autotools mini
  gained `aclocal.m4` so detector confidences reach their maxima.
- `manifest.json` + `fixture-manifest.md` — version record and
  rule → location mapping.
