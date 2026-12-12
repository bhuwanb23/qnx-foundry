# Decisions Log — QNX Foundry

Rule: one row per decision. No silent changes. If a decision changes, add a new row. Do not edit history.
Owner column: fill team names when known.

| Date | # | Decision | Reason (short) | Source | Owner |
|---|---|---|---|---|---|
| 12 Dec 2026 | D01 | Docs only. No code yet. | User asked for brainstorm/docs first | User | — |
| 12 Dec 2026 | D02 | Scope = Cats 3, 4, 5 only | User limit: “I can work on 3,4,5 themes only” | User | — |
| 12 Dec 2026 | D03 | No idea locked until research checked | User: “dont lock any idea yet” | User | — |
| 12 Dec 2026 | D04 | Combine into master platform (all major issues) | User choice after ratings. Full vision in text, core must prove | User + 10/11 | — |
| 12 Dec 2026 | D05 | Idea locked: QNX Foundry, Category 4 | Final spec (Chat F) + canvas 04 | User | — |
| 12 Dec 2026 | D06 | Name: avoid “QNX Forge” (taken). Use `qnx-foundry` after free-check | Existing qnx-forge repo Nov 2026 | Chat E/F, 11 §1 | — |
| 12 Dec 2026 | D07 | Stack: Rust host + C target. Go = fallback only | User chose Chat H over Go-core draft | User, 12 | — |
| 12 Dec 2026 | D08 | Submission core = doctor + port + qemu + 1 proof port | Judges score live repo/video only (11 §0) | 11 §6 | — |
| 12 Dec 2026 | D09 | `trace` = thin wrapper only. No standalone analyzer | Lane saturated 11+ tools | Chat C/D, 10 §1 | — |
| 12 Dec 2026 | D10 | `libqnxcompat` = missing pieces only (timerfd/signalfd/memfd-style) | QNX ships -lepoll/-leventfd | 09 §3, 12 §3.3 | — |
| 12 Dec 2026 | D11 | Bonus target = Best Codelab. Max 1 bonus per project | Rules: cannot win both bonuses | 01 §7, 11 §2 | — |
| 12 Dec 2026 | D12 | Rules DB: start 12–15 tested, grow to 35+ with tests | Untested rules = false claims | 11 §3.3, 12 §3.4 | — |
| 12 Dec 2026 | D13 | Park Cat 3 driver, cats 1–2 out | Skill/risk + user scope | Chat D, 11 §2 | — |
| 12 Dec 2026 | D14 | Store every chat in docs (20) + log here | User request 12 Dec | User | — |
| — | D15 | Proof library = TBD after oss.qnx.com check | Gate for port demo | 14 Q2 | TBD |
| — | D16 | SDP/QEMU/qcc base proof = TBD today? | Gate for all code | 14 Q1 | TBD |

## Rejected ideas (keep for memory)

| Idea | Why rejected | Where rated |
|---|---|---|
| Standalone trace/jitter analyzer | Saturated. Innovation ~1.5/5 | 10 §2, 20 Chat B/C |
| Generic auto-porter alone | Crowded 6+. No platform edge | 10 §2 |
| New epoll/eventfd shim headline | Duplicates QNX ships | 20 Chat F |
| DDK driver v1 | No-driver = no demo risk | 10 §2 |
| Python core CLI | Weak signal + runtime pain vs Rust | 12 §1, 20 Chat H |
| Go-core CLI (draft) | Good fallback, user chose Rust | 12 header |
| Dashboard-first demo | Unfinished TUI hurts Design | 11 §2 |
