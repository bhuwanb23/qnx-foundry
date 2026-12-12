# QNX Global Hackathon — Start Here

Research date: 12 December 2026
Deadline: 15 December 2026, 2:00 pm Eastern Time (ET)
Time left at lock: about 3 days. Hackathon opened 2 Nov 2026 (6-week event).

## Read in this order

1. `README.md` — docs index. What each file is. Locked state. Hard truths.
2. `idea/04-IDEA-CANVAS.md` — locked idea: **QNX Foundry** (Category 4).
3. `idea/11-MASTER-IDEA-CLEAR.md` — full vision: all modules, ratings, submission-core rule.
4. `idea/12-TECH-STACK.md` — Rust + C stack. Rust QNX targets verified (Tier 3).
5. `research/01-HACKATHON-RESEARCH.md` — verified rules, prizes, judging.
6. `research/09-RESEARCH-CAT345-VERIFIED.md` + `research/10-MASTER-SOLUTION-RATED.md` — evidence and fair scores.
7. `archive/20-CHAT-ARCHIVE.md` — every pasted chat, checked. `decisions/13-DECISIONS-LOG.md` — decision history.
8. `decisions/14-OPEN-QUESTIONS.md` — gates Q1–Q3. Answer these before any code.

Templates for the end: `submission/05` checklist, `submission/06` Devpost draft, `submission/07` video script, `decisions/08` notes.
Old picker `research/03` and plan `plan/02` are history. Locked docs above win if they differ.

## Locked idea in 30 seconds

QNX Foundry is one Rust CLI for QNX 8.0 work:
`doctor` → `scaffold` → `port` (star) → `migrate` → `analyze` → `qemu` → `trace` → `dashboard`, plus C `libqnxcompat` for missing pieces only.
Submission core that must work on video: `doctor` + `port` + `qemu` + one proof port with QEMU tests passing. Rest is honest roadmap.

## First steps today

1. Answer Q1 in `decisions/14-OPEN-QUESTIONS.md`: SDP 8.0? QEMU boot? `qcc` hello-world on QNX?
2. Answer Q2: pick 2–3 small proof libraries. Check oss.qnx.com + qnx-ports.
3. Answer Q3: is `qnx-foundry` free on GitHub + Devpost?
4. Only then: file-by-file code architecture. Still no code until base proof passes.

## Official links

- Hackathon: https://qnx.devpost.com/
- Rules: https://qnx.devpost.com/rules
- Dates: https://qnx.devpost.com/details/dates
- QNX Everywhere: https://qnx.software/en/developers/get-started/qnx-everywhere

Devpost is final authority. If a blog or note differs from Devpost, trust Devpost.
