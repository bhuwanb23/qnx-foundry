# Brainstorm Notes — Free Space

No code. Short notes only. Add date + author for each note.
Decisions go in `13-DECISIONS-LOG.md`. Checked chats go in `20-CHAT-ARCHIVE.md`. Gates live in `14-OPEN-QUESTIONS.md`.

## Team

- Names: ______________________
- Skills: ______________________
- Representative (Devpost submitter): ______________________
- Hardware: ______________________

## Ideas tried and dropped

See `13-DECISIONS-LOG.md` § Rejected ideas. Summary: standalone trace analyzer, generic porter alone, epoll shim headline, DDK driver v1, Python core, dashboard-first.

## Open questions for Day 1

- [ ] Can we boot QNX 8.0 in QEMU today? Owner: ______ → `14` Q1
- [ ] SDP 8.0 + `qcc` hello-world on QNX? Owner: ______ → `14` Q1
- [ ] Proof library shortlist checked on oss.qnx.com? Owner: ______ → `14` Q2
- [ ] `qnx-foundry` name free? Owner: ______ → `14` Q3
- [ ] Which QNX mechanism will we prove on video? (qcc build + QEMU tests + patches; resmgr/tracelogger as evidence) → `04`
- [ ] Fallback if core port fails? (doctor + qemu + scaffolded app on QNX + honest report) → `04`

## Notes

### 12 Dec 2026 — Session 1 (research + ratings)

- Scope set to Cats 3/4/5 only. Verified hackathon facts (01).
- Trace lane saturated. Porter lane crowded. Unified CLI = differentiator if proven (09, 10).
- SEC quote unverified. Dropped (20 Chat A).

### 12 Dec 2026 — Session 2 (master choice)

- User chose full master platform. Submission-core rule set: demo only finished QEMU-proven parts (11 §0/§6).
- Name: QNX Forge taken → QNX Foundry proposed (11 §1).

### 12 Dec 2026 — Session 3 (stack choice)

- Go-core draft superseded. User chose Rust + C (Chat H). Rust QNX Tier 3 targets verified (12 §2).
- Docs system built: README index + 13 decisions + 14 gates + 20 archive. Every chat stored.

### 13 Dec 2026

- 

### 14 Dec 2026

- 

## Decisions log

Mirror only. Source of truth is `13-DECISIONS-LOG.md`.

| Date | Decision | Owner |
|---|---|---|
| 12 Dec 2026 | Docs only, cats 3/4/5, master platform, Foundry Cat 4, Rust+C | User |
| 12 Dec 2026 | Core = doctor+port+qemu+proof port. Codelab bonus target | See 13 D04–D11 |
