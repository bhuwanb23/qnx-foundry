# 3-Day Plan — 12 to 15 December 2026

Deadline: 15 December 2026, 2:00 pm Eastern Time (ET)
Rule for the whole plan: submit at least 3 hours early. Target submit time: 15 Dec, 11:00 am ET latest.

Convert ET to your local time on day 1 and write both times here:
- Deadline ET: ______
- Deadline my time: ______

## Day 1 — 12 December: Setup + Pick + Prove

Goal by end of day: QNX runs in QEMU, one idea is chosen, repo exists.

| Block | Task | Done? |
|---|---|---|
| 1 | Join hackathon on Devpost. Note your Devpost account email. | [ ] |
| 2 | Register for QNX Everywhere. Download QNX SDP 8.0. | [ ] |
| 3 | Follow official Quick Start. Boot QNX 8.0 in QEMU. Run one sample. Screenshot/record proof. | [ ] |
| 4 | Pick exactly 1 category. Pick exactly 1 idea (see 03-IDEA-PICKER.md). Fill 04-IDEA-CANVAS.md. | [ ] |
| 5 | Create public GitHub/GitLab/Bitbucket repo. Add open-source LICENSE file. Add README skeleton (see 06). | [ ] |
| 6 |_agree team roles + who is Representative for Devpost submit. | [ ] |
| 7 | Write fallback: if idea fails tomorrow, what is the smaller demo? | [ ] |

Stop rule: If QEMU does not boot by end of Day 1, switch to Host Tooling category or a QEMU sample-based port. Do not lose Day 2 to install problems.

## Day 2 — 13 December: Build the Core

Goal by end of day: end-to-end demo works once, on QNX or host tool.

| Block | Task | Done? |
|---|---|---|
| 1 | Build core flow only: input -> QNX processing -> output. No extra features. | [ ] |
| 2 | Add ONE real QNX-specific mechanism and name it in code/README (message passing, resource manager, timed thread, watchdog/supervisor, priority/scheduling, hermetic process isolation, etc. — only if you actually use it). | [ ] |
| 3 | Test in a clean run: reboot target/QEMU, rebuild, run. Fix build errors. | [ ] |
| 4 | Write build/run instructions with exact commands you used. | [ ] |
| 5 | Dry-run demo on phone/camera. Time it. Must be under 3 minutes. | [ ] |
| 6 | Draft Devpost text in 06-DEVPOST-DRAFT-TEMPLATE.md. | [ ] |

Stop rule: No new features after core works. Polish beats features now.

## Day 3 — 14 December: Polish + Video + Draft Submit

Goal by end of day: video uploaded, Devpost draft complete, repo public and clean.

| Block | Task | Done? |
|---|---|---|
| 1 | Final polish: fix README, screenshots, sample output. Remove secrets/large files. | [ ] |
| 2 | Record final video (<3 min). Use 07-VIDEO-SCRIPT-TEMPLATE.md. Show QNX running, not only slides. | [ ] |
| 3 | Upload video to YouTube as Public. Check link in a private/incognito window. | [ ] |
| 4 | Fill Devpost draft submission fully. Save draft. | [ ] |
| 5 | Ask a teammate/friend to follow README from scratch. Fix gaps. | [ ] |
| 6 | Optional bonus: if time is left, write a short QNX 8.0 codelab/tutorial and add its URL. Only if core submit is safe. | [ ] |

## Day 4 — 15 December: Submit Early

| Time (ET) | Task | Done? |
|---|---|---|
| Morning | Final check with 05-SUBMISSION-CHECKLIST.md. Repo public? License visible? Video public and under 3 min? | [ ] |
| By 11:00 am ET | Click final Submit on Devpost. Screenshot confirmation. | [ ] |
| After submit | Do not rely on edits. If you find a broken link, fix the repo/video only if Devpost rules allow and time remains; note rule: after period ends you cannot change submission. | [ ] |
| 2:00 pm ET | Deadline passes. Submission period ends. | [ ] |

## After deadline

- Judging + public voting: 15 Jan — 29 Jan 2027.
- Winners: on/around 4 Feb 2027.
- Keep repo public and working until judging ends.
- Share the project link for community voting in January (honest sharing only; no fake votes).

## Risks and fixes

| Risk | Fix |
|---|---|
| QNX install/boot fails | Use QEMU sample path only. Ask in Devpost Discussions. Switch category to Developer Tooling if needed. |
| Idea too big | Cut to one flow, one input, one output, one QNX feature. |
| Video too long or shows no QNX | Re-record. Show boot/QEMU/host-tool run first 30 seconds. |
| Repo private or no license | Make public. Add standard LICENSE file. Verify About section shows license. |
| Last-minute upload fail | Submit draft early. Keep video upload done on 14 Dec. |
