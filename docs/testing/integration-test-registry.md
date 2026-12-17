# Integration Test Registry (§12.0.4)

Every integration test carries an `IT-<MODULE>-<NNN>` ID in a
doc-comment at its definition site. This registry is the
human-readable index. A drift-guard test
(`crates/foundry-cli/tests/registry.rs`) asserts that every ID
cited in test sources appears here, and every row marked
`implemented` below is cited by at least one test. Part 2 rows
are listed as `planned` and are not yet enforced.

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

## Part 2 (§12.6–§12.11) — planned

| ID | Module | Description | Class | Status |
|---|---|---|---|---|
| IT-ANALYZE-BF-001..003 | analyze | Buildfile fixtures A(CLEAN)/B(WARNINGS, 4 planted)/C(UNSAFE) verdicts + finding IDs | offline | planned |
| IT-ANALYZE-LOG-001..003 | analyze | Log fixtures A(HEALTHY)/B(DEGRADED+burst)/C(CRITICAL) verdicts, sparkline, dominant component | offline | planned |
| IT-QEMU-001..004 | qemu | Boot/status/stop lifecycle, deploy+test, port conflicts, stale-state recovery | online | planned |
| IT-TRACE-001 | trace | Capture→summary→check on tracelogger workload, TC-004 WARNING only | online | planned |
| IT-DASHBOARD-001..003 | dashboard | Smoke start/stop, minimum-size guard, panic recovery | offline | planned |
| Scenario A | e2e | New-project workflow (doctor→scaffold→migrate CLEAN) | offline | planned |
| Scenario B | e2e | Port-and-verify workflow across three JSON reports | toolchain | planned |
| Scenario C | e2e | Doctor-gated CI workflow from `--json` output | offline | planned |
