# Video Script Template — Under 3 Minutes

Rules: Public YouTube. Under 3:00. Show the project running on its target (QEMU/hardware) or host tool working on QNX software. No unlicensed music/trademarks. Judges need not watch past 3 minutes.

## Shot list (fill times after a dry run)

| Time | You show | You say / caption | QNX proof on screen |
|---|---|---|---|
| 0:00–0:15 | Title + one-line problem | "[User] needs [X]. [Project] does it on QNX 8.0." | QEMU/target name visible |
| 0:15–0:45 | Start command / boot | "Build for QNX 8.0 SDP, target [QEMU/board]. Run: [command]." | Real terminal/output |
| 0:45–1:45 | Normal run | Captions for each step: input -> processing -> output | Named QNX mechanism working |
| 1:45–2:30 | Fault/change case | "[Fault]. Supervisor/QNX service reacts in [time] by [safe action]." | Reaction visible, not only narration |
| 2:30–3:00 | Result + close | "[User] gets [result]. Why QNX: [one line]. Code: public repo, link below. Limits: [simulation/QEMU]." | Final output held on screen |

## Recording checklist

- [ ] Clean desktop/terminal. No secrets, tokens, personal data.
- [ ] Font large enough to read. Zoom terminal if needed.
- [ ] Hold each output 2 seconds so judges can read it.
- [ ] Speak slowly or use clear captions. English.
- [ ] Use royalty-free/no music unless licensed. Silent + voice is safest.
- [ ] Dry run timed with a phone timer. Cut anything past 3:00.
- [ ] Upload as Public on YouTube. Test link logged out.
- [ ] Put the same build/run commands in the video description as in the README.

## Failure fixes

- Video shows only slides → re-record with live QNX run.
- Output too fast to read → add pauses/captions; slow the demo.
- QNX proof unclear → show QEMU/target, QNX version line, and named mechanism in first 30 seconds.
