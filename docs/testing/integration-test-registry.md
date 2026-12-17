# Integration Test Registry (§12.0.4)

Every integration test carries an `IT-<MODULE>-<NNN>` ID in a
doc-comment at its definition site. This registry is the
human-readable index. A drift-guard test
(`crates/foundry-cli/tests/registry.rs`) asserts that every ID
cited in test sources appears here, and every row in the
implemented sections (Part 1 + Part 2 below, down to the Future
section) is cited by at least one test.

Classification: `offline` = no QEMU/SDP/network needed (§12.0);
`toolchain` = needs gcc+cmake on PATH (online-by-host, skipped
with a message when absent); `online` = needs `FOUNDRY_QEMU_TEST=1`
plus SDP + QEMU (§12.7/§12.8).

## Part 1 (§12.0–§12.5) — implemented

| ID | Module | Description | Class | Est. runtime | Expected verdicts |
|---|---|---|---|---|---|
| IT-DOCTOR-001 | doctor | Mock A → exit 0, READY, 39/39 PASS, 9 categories | offline | <1 s | READY |
| IT-DOCTOR-002 | doctor | Mock B → exit 1, PARTIAL, exactly 8 FAIL/WARN IDs | offline | <1 s | PARTIAL |
| IT-DOCTOR-003 | doctor | Mock C → exit 2, NOT READY, Layer-2 SKIP cascade | offline | <1 s | NOT_READY |
| IT-DOCTOR-004 | doctor | `--json` schema: verdict/checks/timestamp/summary keys, per-check keys | offline | <1 s | READY |
| IT-DOCTOR-005 | doctor | Terminal render: ✅/❌ icons, summary line | offline | <1 s | PARTIAL |
| IT-DOCTOR-006 | doctor | `--fix --yes` reports automatable fixes + manual-intervention note, exit stays 1 | offline | <1 s | PARTIAL |
| IT-DOCTOR-007 | doctor | Mock A wall time < 3 s (parallel model) | offline | <1 s | READY |
| IT-SCAFFOLD-001 | scaffold | `app` template structure + CMakeLists/qcc + slog2_register + signals + README name | offline | <1 s | exit 0 |
| IT-SCAFFOLD-002 | scaffold | `resmgr` order landmarks + client 7 markers + `-lresmgr -ldispatch -lio` | offline | <1 s | exit 0 |
| IT-SCAFFOLD-003 | scaffold | `service` ChannelCreate/MsgReceivePulse + ConnectAttach/MsgSendPulse + both binaries | offline | <1 s | exit 0 |
| IT-SCAFFOLD-004 | scaffold | `port` toolchain file w/ QNX_HOST expansion + PORTING.md notes + libqnxcompat | offline | <1 s | exit 0 |
| IT-SCAFFOLD-005 | scaffold | Wizard stdin → same output as non-interactive path | offline | <1 s | exit 0 |
| IT-SCAFFOLD-006 | scaffold | Second run over existing dir errors, tree untouched | offline | <1 s | exit != 0 |
| IT-PORT-001 | port | 37-rule coverage: all rule IDs detected/fix-attempted (binary gate + in-process matcher coverage) | toolchain | seconds | PORTED/PARTIAL |
| IT-PORT-002 | port | Per-rule spot checks: 37-row patched-landmark table from fixture manifest | toolchain | seconds | landmarks present |
| IT-PORT-003 | port | Build-system detection cmake/meson/autotools, confidence > 0.8 | toolchain | seconds | detected labels |
| IT-PORT-004 | port | Convergence stall detected, exits STALLED, no infinite loop | toolchain | seconds | STALLED |
| IT-PORT-005 | port | Regression detected (`new > 2× fixed`), offending patch reverted | toolchain | seconds | regression reported |
| IT-PORT-006 | port | `[qnx-port]` patch set applies via `git am`, one commit per iteration | toolchain | seconds | clean apply |
| IT-PORT-007 | port | Report formats terminal/markdown/html/json well-formed (from generated report files) | toolchain | seconds | all parse |
| IT-PORT-008 | port | Empty project → CLEAN, exit clean | toolchain | <1 s | CLEAN |
| IT-PORT-009 | port | Already-ported project → zero matches, files unmodified | toolchain | <1 s | CLEAN |
| IT-PORT-010 | port | Violation inside `#ifdef __linux__` untouched (guard-aware) | toolchain | <1 s | suppressed |
| IT-MIGRATE-001 | migrate | All 59 pattern IDs present in scan JSON for qnx7 fixture | offline | <1 s | 59 IDs |
| IT-MIGRATE-002 | migrate | Effort score + band (MINOR/MODERATE/MAJOR) per calibration fixture | offline | <1 s | band labels |
| IT-MIGRATE-003 | migrate | `--ci` exit codes: BREAKING fixture → 2, CLEAN → 0 (actual semantics) | offline | <1 s | 2 / 0 |
| IT-MIGRATE-004 | migrate | Watch: baseline → file edit → delta reported → clean kill | offline | seconds | delta > 0 |
| IT-MIGRATE-005 | migrate | `--checklist` dedup: 10× io-pkt → exactly 1 entry | offline | <1 s | 1 entry |

## Part 2 (§12.6–§12.11) — implemented

| ID | Module | Description | Class | Status |
|---|---|---|---|---|
| IT-ANALYZE-BF-001 | analyze | Buildfile A (demo) verdict CLEAN, exit 0, zero findings | offline | implemented (SDP-less; BF-STR-003 path unit-covered) |
| IT-ANALYZE-BF-002 | analyze | Buildfile B verdict WARNINGS, exactly 4 planted findings, SEC-005 did-you-mean `slog2_write` | offline | implemented |
| IT-ANALYZE-BF-003 | analyze | Buildfile C verdict UNSAFE, `--ci` exit 1 (actual semantics; spec said 2), SEC-002 on `capabilities=ALL`, capability summary lists sshd | offline | implemented |
| IT-ANALYZE-LOG-001 | analyze | Log A verdict HEALTHY/HIGH CONFIDENCE, `--ci` exit 0, 500 entries, 0 parse warnings | offline | implemented |
| IT-ANALYZE-LOG-002 | analyze | Log B verdict DEGRADED, burst dominant pattern ×400, `app` dominant (410 ERROR), 20-bucket timeline, trend INCREASING | offline | implemented |
| IT-ANALYZE-LOG-003 | analyze | Log C verdict CRITICAL/HIGH, `--ci` exit 2, `procnto` dominant critical source (50) | offline | implemented |
| IT-QEMU-001 | qemu | Boot→status→stop: dry-run cmdline/ports + empty-state offline; READY poll + port ranges + stop online | offline + online legs | implemented (online legs gated FOUNDRY_QEMU_TEST=1, NOT VERIFIED here) |
| IT-QEMU-002 | qemu | Deploy→test: usage/not-running errors offline; deploy + PASS verdict online | offline + online legs | implemented (online legs gated) |
| IT-QEMU-003 | qemu | Port conflicts: named dry-run + flag validation offline; twin-boot distinct ports online | offline + online legs | implemented (online legs gated) |
| IT-QEMU-004 | qemu | Stale-state recovery: fabricated dead-PID READY file → status STOPPED, file rewritten `pid: null` | offline | implemented (fully offline; spec said DEAD, actual STOPPED) |
| IT-TRACE-001 | trace | Capture→summary→check: missing/absent-traceprinter exit codes offline; stub-traceprinter summary+check (Unix); live capture online with TC-004 WARNING expected | offline + online leg | implemented (online leg gated, NOT VERIFIED here) |
| IT-DASHBOARD-001 | dashboard | Smoke start/stop adapted: non-TTY refusal exit 1 + actionable message (TTY frame/q-keypress covered in-process, Phase 10) | offline | implemented (adapted) |
| IT-DASHBOARD-002 | dashboard | Flag validation before TTY check (`--refresh-ms` range, `--theme` names) exit 2 | offline | implemented (min-size guard is TTY-only, deviation) |
| IT-DASHBOARD-003 | dashboard | `--test-panic` non-TTY graceful exit 1 (panic-hook restore covered in-process) | offline | implemented (adapted) |
| IT-SCENARIO-001 | e2e | Scenario A new-project workflow: doctor Mock A READY → scaffold app → build-test attempted → migrate scan CLEAN | offline | implemented |
| IT-SCENARIO-002 | e2e | Scenario B port-and-verify: in-process 37-rule port → migrate patched tree CLEAN → analyze demo buildfile CLEAN → JSON/timestamp checks | offline (port leg in-process; binary leg toolchain-gated elsewhere) | implemented |
| IT-SCENARIO-003 | e2e | Scenario C doctor-gated CI: Mock B PARTIAL exit 1, downstream JSON consumer extracts the 8 failing IDs with remediation text | offline | implemented |
| IT-FIXTURE-001 | fixtures | Fixture integrity: every file under `tests/fixtures/` matches its SHA-256 in `checksums.json` (LF-normalized) | offline | implemented (§12.11) |

## Future

Phase 16 hardening items (real-library porter trials, macOS host,
performance) and Phase 17 stretch goals have no integration-test
rows yet; when implemented they land above with IDs and this
section shrinks accordingly.
