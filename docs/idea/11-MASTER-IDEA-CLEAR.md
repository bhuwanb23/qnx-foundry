# Master Idea — Clear and Proper (QNX Forge / Foundry Concept)

Date: 12 Dec 2026. Deadline: 15 Dec 2026, 2:00 pm ET. No code yet.
Scope: ONLY Category 3, 4, 5. User chose: combine all major issues into one master solution.
This doc absorbs useful points from all three other AI responses. Bad points are dropped with reasons.

## 0. User decision and the one hard truth

- User decision: go with the full master platform (all 7 modules + useful extras), timeline for submission is not the build limit. We can submit idea details on Devpost and keep building the repo after.
- HARD TRUTH (must stay in every plan): Devpost judges what exists and is linked at submission. Stage One = pass/fail on QNX 8.0 use. Stage Two scores the live repo + video. You cannot get points for modules that are only described in text. So the submission text can show the full vision, but the video and repo must show real working parts. The rest must be clearly marked roadmap, not claimed as done.
- That is why this doc has two layers: (A) Submission-ready core = what must work on camera, (B) Full master vision = all 7 modules, shown as roadmap + any finished parts.

## 1. Why combine? (the honest case)

- QNX's verified priority: grow the ecosystem (John Wall), open Ports contributions (Nov 2026), and fix "no automated way for upstream maintainers to verify builds" (QNX blog, 23 Nov 2026). One platform that covers check -> scaffold -> port -> migrate -> analyze -> QEMU -> trace -> dashboard speaks to all three.
- Lane check (verified, Dec 2026): trace/jitter tools are saturated (qnx-rtcheck, QNXScope, qnx-trace-lens, kevgate, NeutrinoLens and more). Generic auto-porters are also crowded (qnx-porter, qnx-port-doctor, qnx-mcp, qnxscout, ntoscout). Single-purpose tools are the norm. A unified CLI is the only clear differentiator left — if it is finished enough to prove.
- Name: "QNX Forge" is TAKEN (Node.js host tool, Nov 2026) and a QNXForge MCP entry also exists. Working names: qnx-foundry, qnxctl, qnx-devkit. Pick one fresh name after a GitHub/Devpost search. This doc uses "Forge/Foundry" as concept only.

## 2. What the other AIs got right — and what we absorb

| Source point | Verdict | How we use it |
|---|---|---|
| Trace/jitter lane is saturated; other AI #1 pick was wrong | CORRECT (verified 8-11 tools) | Do NOT build a standalone trace analyzer. Keep only a thin `trace` wrapper as supporting proof. |
| Auto-porter lane is crowded | CORRECT (5-6 tools) | Do NOT sell "generic porter" alone. Sell porter + QEMU tests + clean patches/PR as one module inside the platform. |
| Unified platform is the differentiator | PARTLY (unified MCP tools exist, but no verified CLI does doctor+scaffold+port+migrate+analyze+qemu+trace+dashboard with test proof) | This is our headline claim. Must be worded carefully: "first unified CLI that proves a port with QEMU tests", not "nobody did unified". |
| 6-week hackathon; competitors had more time | CORRECT (opened 2 Nov 2026) | Explains competitor polish. Our defence is scope + proof, not hours. |
| POSIX shim is high ceiling | PARTLY, but QNX already ships -lepoll/-leventfd | Absorb as `libqnxcompat` ONLY for missing pieces (timerfd/signalfd/memfd helpers) with tests. Do not rebuild epoll/eventfd. Mark as stretch. |
| Single sharp Cat 5 port, real upstream PR | CORRECT and useful | Absorb into `port`: every proof port ends with upstream-ready patches + PR link. Pick libraries tied to QNX robotics/medical/industrial push, verified missing on oss.qnx.com. |
| "Real-time contract" story; dig into .kev/pidgin/slog2 evidence | CORRECT as narrative | Use in README/video. `analyze` + `trace` modules show this. Do not claim safety certification. |
| Dashboard/TUI wins Design | WEAK (competitors have dashboards; TUI demos poorly in 3 min) | Keep dashboard in vision, but v1 demo uses clean terminal/HTML report. TUI is last priority. |
| Bonus: Best Use of QNX Tech via trace | WEAK (rtcheck etc. stronger) | Target Best Codelab bonus ("port X to QNX 8.0 in 10 minutes"). One project = max 1 bonus. Do not promise $21,000. |

## 3. The master solution — all modules, clear roles

One CLI. One shared core (qcc wrapper + error parser, Linux->QNX fix rules, QEMU lifecycle, git patch generator). Category: submit as Category 4 (Developer Tooling) if headline is the CLI. The proof port inside the repo is evidence. Category 5 only if headline becomes the port itself. Pick exactly one on the form.

### Module 1 — `doctor` (Environment readiness)
Checks: host OS/CPU/RAM/disk, QEMU version, SDP 8.0 install (finds qcc, mkqnximage), license folder. Output: clear pass/fail list + fix steps, `--json` for CI. Pain killed: setup confusion for Linux developers new to QNX.

### Module 2 — `scaffold` (Project generator)
`app` (C/C++ skeleton), `driver` (DDK-pattern template), `port <url>` (porting workspace), `bsp` (template) — each with QNX Makefile, CMake toolchain file, QEMU boot script, README, LICENSE, .gitignore. Pain killed: blank-screen start.

### Module 3 — `port` ⭐ STAR (Automated library porter)
Clone upstream -> detect build system (CMake/Meson/Autotools/Make) -> generate QNX toolchain -> first qcc build -> map errors to verified fix rules -> apply one fix per patch -> rebuild (bounded rounds) -> QEMU boot (mkqnximage) -> deploy -> run upstream tests -> report (MD/HTML/JSON) + git patch set + upstream PR draft.
Rules start at 12-15 verified rules (-lsocket, libregex/paths, SA_RESTART, IOV_MAX, d_type, _QNX_SOURCE, platform-guard #error, epoll->-lepoll, eventfd notes, APS-removed warning, io-pkt->io-sock headers). Grow to 35 only as each rule is tested. Honest stop: if a library needs native rewrite, report it. Never fake a pass.
Differentiation (provable, not claimed): QEMU test proof + per-fix patches + PR-ready output + `libqnxcompat` link option (see §4).

### Module 4 — `migrate` (QNX 7.x -> 8.0 assistant)
Scans source/buildfiles for: io-pkt -> io-sock, devnp-* -> devs-*/mods-*, QNET use, removed utilities (telnet/ftp/inetd/dhclient/autoipd/rtsold/qtalk), APS patterns, old InterruptAttach patterns. Output: prioritised report with replacement snippets. Report-only in v1; no auto-rewrite claims.

### Module 5 — `analyze` (Buildfile linter + log analyzer)
`analyze buildfile`: mkifs .build checks (io-pkt leftovers, procnto-smp-instr, waitfor vs started services, qconn in production, default passwords). `analyze logs`: slog2 severity histogram, error bursts, health verdict, JSON for CI. Pick-one-first if time is short; both in vision.

### Module 6 — `qemu` (One-command QEMU manager)
`boot` (correct virt/aarch64 or x86_64 flags, virtio, SSH forward), `deploy <binary>` (scp), `test <binary>` (deploy+run+capture exit code), `shell` (ssh). This is shared core for `port`, not a separate demo act.

### Module 7 — `trace` (Lightweight kernel-trace wrapper ONLY)
Wrap tracelogger -> traceprinter -> one-line scheduling summary (wake-up latency, obvious inversion flag). Job: QNX-specific evidence, not a competitor to rtcheck/NeutrinoLens. Full analyzer explicitly OUT.

### Module 8 — `dashboard` (TUI overview) — VISION, LAST PRIORITY
Rich/Textual overview: doctor status, QEMU instances, port status, recent builds. Cut from submission demo unless finished early. Terminal/HTML reports replace it in v1.

## 4. Absorbed extras (from other AIs, scoped honestly)

1. `libqnxcompat` (stretch, Cat 4/5 supporting lib): small C helpers ONLY where QNX ships nothing — timerfd/signalfd/memfd_create-style helpers on QNX primitives (timer_create, pipes, shm_open), each with a test that runs on QNX. Do NOT re-implement epoll/eventfd (QNX provides -lepoll/-leventfd; QNX Porting Guide recommends shim files). If it cannot be tested in QEMU, it does not ship.
2. Upstream PR generation: `port` emits one-patch-per-fix git patches + a PR description draft (upstream URL, QNX version, test results). Real PR link in submission upgrades credibility more than any claim.
3. Library choice rule: small, permissive licence, has tests, verified missing on oss.qnx.com/qnx-ports, tied to QNX robotics/medical/industrial direction. No gRPC/ROS 2 headline ports in v1.
4. Narrative: "prove your real-time contract" — trace/analyze show timing evidence; port shows tests pass on QNX. Language only, no certification claims.

## 5. Fair rating (updated, with your "submit now, build after" plan)

| Idea | Tech | Design | Impact | Innovation | Total | Note |
|---|---|---|---|---|---|---|
| Standalone trace analyzer | 3.5 | 3.5 | 3.5 | 1.5 | 12.0 | Saturated. Dropped as headline. |
| Generic auto-porter alone | 3.5 | 4.0 | 4.0 | 2.5 | 14.0 | Crowded. Kept only inside platform. |
| Full master, all 8 modules (vision) | 4.0 | 4.5 | 4.5 | 3.5 | 16.5 if finished | Submission text can describe full vision. |
| Full master, realistic at submission | 3.5 | 3.5 | 4.0 | 3.5 | ~14.5 | Unfinished modules lower Tech/Design if demoed broken. |
| Submission core: doctor+port+qemu+1 proof port (must-work layer) | 4.0 | 4.0 | 4.5 | 3.5 | 16.0 | This layer carries the score. Vision modules support, never replace it. |
| Shim alone / single port alone / DDK driver alone | — | — | — | — | 13.0 / 13.0 / ~8 realistic | Absorbed or dropped per §2. |

Rule: judges score what they can run and watch. Describe all 7 modules in Devpost text and README roadmap. Demo and claim only finished, QEMU-proven parts. Label roadmap clearly. That protects Stage One and Stage Two.

## 6. Submission-now / build-after plan (your timeline point, made safe)

- On Devpost: full vision text (all modules), category 4, working name, repo link, video of the must-work core, codelab tutorial link. Roadmap section lists remaining modules with honest status.
- In repo README: same split — "Works today" (with exact commands + evidence) vs "Roadmap" (design done, build in progress).
- After submission: continue modules in order port-hardening -> migrate/analyze -> scaffold -> trace -> dashboard -> libqnxcompat. Update repo; do not edit Devpost claims to fake completion.
- Video (<3 min) must show real QNX: doctor pass -> port on named library (errors -> fixes) -> QEMU tests pass -> report/patches/PR. No dashboard/TUI act unless it runs live.

## 7. Proof checklist (before claiming any module "done")

- [ ] qcc build for QNX 8.0 shown (not host gcc)  [ ] QEMU boot+deploy+test exit code shown
- [ ] Upstream test pass/fail/skip counts honest  [ ] Patches apply cleanly (patch -p1)
- [ ] Name search clean (GitHub + Devpost)  [ ] Public repo + LICENSE + run instructions
- [ ] Video public YouTube <3 min, QNX on screen  [ ] Codelab tutorial tested step-by-step

## 8. Open decisions (next step, no code yet)

1. Fresh name: qnx-foundry / qnxctl / qnx-devkit (verify free)?
2. Proof library shortlist (2-3 small libs, check oss.qnx.com + qnx-ports + upstream issues)?
3. SDP 8.0 + QEMU + qcc hello-world working today? (gating question)
4. Approve this doc as the locked master idea? Then fill 04-IDEA-CANVAS.md from it.

Sources: see 09-RESEARCH-CAT345-VERIFIED.md §8 and 10-MASTER-SOLUTION-RATED.md §6. SEC "developer friction" quote remains unverified — do not use.

Status: MASTER IDEA CLEAR. Not locked until §8 answers. Next: your answers, then canvas.
