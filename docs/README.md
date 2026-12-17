# Docs Index — QNX Foundry (Read This First)

Date: 12 December 2026 (index); last updated with the Phase 13 docs pass.
Project: **QNX Foundry** — one Rust CLI for QNX 8.0 work. Category 4. Licence Apache 2.0.
State: Phases 0–12 built and audited; Phase 13 documentation complete.
SDP-gated verification (qcc compile, QEMU boot, traceprinter) is one
runbook pass away on a licensed host — see
`architecture/completion-audit.md` for the phase-by-phase status.

## Folder map

```
docs/
  README.md              <- this index. Root only.
  00-START-HERE.md       <- entry point. Root only.
  research/              <- verified facts and fair ratings
  idea/                  <- locked idea canvas, master idea, tech stack
  plan/                  <- day plan, master plan, per-phase specs
  architecture/          <- how the built code is organised
  decisions/             <- decisions log, open gates, brainstorm notes
  archive/               <- every pasted chat, checked
  submission/            <- final checklist, Devpost draft, video script
```

New work goes in the matching sub-folder. Do not dump files in `docs/` root.

## Reading order (30 minutes)

| # | File | What it gives you | Status |
|---|---|---|---|
| 00 | `00-START-HERE.md` | Entry point, deadline warning, first steps | Living |
| 01 | `research/01-HACKATHON-RESEARCH.md` | Verified rules, dates, prizes, judging (Stage One + 4 scores) | Locked facts |
| 02 | `plan/02-3-DAY-PLAN.md` | Day plan 12–15 Dec. Partly superseded by idea/11 §6 | Living |
| 03 | `research/03-IDEA-PICKER.md` | Early broad picker (cats 1–5). History only | History |
| 04 | `idea/04-IDEA-CANVAS.md` | Locked one-page idea: QNX Foundry | Locked 12 Dec |
| 09 | `research/09-RESEARCH-CAT345-VERIFIED.md` | Cats 3/4/5 pains, competitors, QNX priorities | Evidence |
| 10 | `research/10-MASTER-SOLUTION-RATED.md` | Fair rating of all ideas | Evidence |
| 11 | `idea/11-MASTER-IDEA-CLEAR.md` | Full master idea: all modules + ratings | Locked direction |
| 12 | `idea/12-TECH-STACK.md` | Rust + C stack. Verified QNX targets (Tier 3) | Locked direction |
| 13 | `decisions/13-DECISIONS-LOG.md` | Every decision, date, reason, owner | Living |
| 14 | `decisions/14-OPEN-QUESTIONS.md` | Gates Q1–Q6 that block code start | Living |
| 20 | `archive/20-CHAT-ARCHIVE.md` | All pasted chats: claim, verdict, kept/dropped | Archive |
| 05 | `submission/05-SUBMISSION-CHECKLIST.md` | Final Devpost checklist | Template |
| 06 | `submission/06-DEVPOST-DRAFT-TEMPLATE.md` | Copy-paste submission text | Template |
| 07 | `submission/07-VIDEO-SCRIPT-TEMPLATE.md` | <3 minute video plan | Template |
| 08 | `decisions/08-BRAINSTORM-NOTES.md` | Free notes. Mirror of 13 for quick edits | Living |
| 21 | `architecture/phase1-core-services.md` | Six core services, test seams, proven vs not proven | Living |
| 22 | `architecture/phase1-audit.md` | Spec vs code vs proof, line by line (1.1–1.8) | Living |
| 23 | `architecture/phase2-doctor.md` | All 39 checks, verdicts, JSON/CI use, `--fix` | Living |

## Current locked state

- **Idea:** QNX Foundry. One CLI: `doctor`, `scaffold`, `port`, `migrate`, `analyze`, `qemu`, `trace`, `dashboard` + `libqnxcompat` (missing pieces only).
- **Submission core (must work on video):** `doctor` + `port` + `qemu` + one verified proof port. Rest = roadmap.
- **Stack:** Rust host (clap, tokio, tree-sitter + regex, serde) + C target (qcc). Ratatui dashboard last.
- **Bonus target:** Best Codelab (one bonus max per project).
- **Name:** `qnx-foundry` proposed. Verify free before repo creation.

## Hard truths (keep in every plan)

1. Judges score the live repo + video at submission. Text-only modules score zero. Label roadmap honestly.
2. One project wins at most one bonus. No $21,000 stack.
3. Trace lane saturated (11+ tools). Porter lane crowded (6+). Win with proof, not claims.
4. QNX ships `-lepoll`/`-leventfd`. Shim = missing pieces only, with QNX tests.
5. SEC “developer friction” quote is unverified. Do not use it.
6. Rust QNX targets are Tier 3 (may not work). Roadmap only until tested.

## Next step

Answer gates Q1–Q3 in `decisions/14-OPEN-QUESTIONS.md`. Then code architecture in `idea/`. No code before gates pass.
