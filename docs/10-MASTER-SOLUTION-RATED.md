# Master Solution — Rated Fairly, No Idea Locked Yet

Date: 12 Dec 2026. Deadline: 15 Dec 2026, 2:00 pm ET.
Scope: ONLY Category 3 (Low-level), Category 4 (Developer Tooling), Category 5 (OSS Ports).
Question: Why not combine everything into one master solution? Answer: yes, combine — but narrow the first release. A wide plan that does not finish loses. A narrow plan that finishes and verifies can win.

Judging (4 equal criteria, 25% each): Technological Implementation, Design, Potential Impact, Innovation & AI Creativity. Stage One is pass/fail on real QNX 8.0 use. See 01-HACKATHON-RESEARCH.md.
Bonus rule: one project can win at most 1 bonus prize. So "up to $21,000" in pasted text is wrong. Max realistic stack: 1 overall/category prize + 1 bonus (choose Codelab OR Best Use of QNX Tech) + Community Choice (no cash). Do not plan for both bonuses.

## 1. Live field check (verified, Dec 2026)

### Trace / jitter / priority-inversion tools — CROWDED (verified)
- qnx-rtcheck: tracelogger → CI gate; caught 12,031 µs inversion, fix with PTHREAD_PRIO_INHERIT → 23 µs. Real SDP install in GitHub Actions. https://github.com/Emart29/qnx-rtcheck
- QNXScope (Devpost): traceprinter MSG_SENDV→REPLY RTT p50/p95/p99, priority-inheritance flags, IFS audit. https://devpost.com/software/qnxscope
- LatencyLens, kevlint, qnx-trace-copilot, NeutrinoLens, rtcollector-qnx, qnx-blueprint — all parse .kev/traceprinter for inversion/latency. (URLs in 09 doc + search results.)
Verdict: The other AI was wrong to call this lane empty. At least 7 live tools do this. A standalone trace analyzer = 8th copy. Innovation score will be low.

### Auto-porters — CROWDED (verified, see 09 doc)
qnx-porter (61-lib campaign, author-reported), qnx-port-doctor (jq/libevent/cJSON/libuv/tmux logs), qnx-mcp (36 rules, live-verified), qnxscout, ntoscout (static only, admits no qcc compile).
Verdict: A generic scan→fix→rebuild porter is also crowded. Differentiation must be provable (e.g. upstream-ready PR + aports recipe + tests in QEMU), not claimed.

### Unified platforms — PARTLY FOUND (important correction)
Pasted text names qnxdev, qnx-host-kit, qnx-developer-assistant as narrow. This search did NOT confirm those exact repos. It DID confirm unified tools exist:
- qnx-mcp (manvendersingh21): 10 MCP tools covering build/deploy/run + porting rules + traceprinter/pidin/slog2.
- qnx-mcp (NikhilGogu): 21 typed tools, offline --check doctor, 380 offline tests.
- QNX MCP Copilot: pidin + IPC queues + slog2 + traceprinter + dashboard + replay simulator.
- QNEForge/QNXForge safety inspector: mkifs + secpol + IPC audit + MCP + codelab.
Verdict: "Nobody has done unified" is FALSE. Several teams combine doctor/build/run/trace/log. No verified tool was found that does ALL of: doctor + scaffold + porter with PR generation + 7.x→8.0 migrator + buildfile linter + QEMU manager + dashboard in one CLI with real test proof. That full combination is still open — but each module alone has a competitor. Judges will compare module by module.

### Shim library — ALREADY EXISTS in QNX ports (verified)
- QNX ships compat libs: -lepoll (qnx-ports/epoll), -leventfd; wayland/foot/python3 link them. QNX Porting Guide recommends shim files for eventfd/signalfd/timerfd.
- QNX agent-skills + qnxscout RULES.md document the same mapping.
Verdict: Building a new epoll/eventfd shim duplicates QNX's own ports. A shim entry would need a missing piece (e.g. timerfd/signalfd done well + tests), not a fresh epoll clone. High risk, low novelty.

### Category 3 drivers — EXISTS but rare (verified)
- ivshm Devpost (29 Nov 2026): real QNX resource-manager driver, pci_device_attach, /dev/ivshm0 read/write/devctl/mmap, 100 Hz mailbox, verified in QEMU. https://devpost.com/software/ivshm-qemu-ivshmem-driver-for-qnx-8-0
- qshim, resfuzz: resource-manager test/fuzz tools (Cat 4).
Verdict: Cat 3 has real competition too, but far fewer entries. Still needs DDK skill + QEMU driver proof in 3 days. Highest risk for a first-time QNX developer.

## 2. Fair rating of every idea (1–5 per criterion; max 20)

Scores use VERIFIED crowding + your constraints (software engineer, no QNX driver history stated, ~3 days, QEMU path). "Realistic" = what you can finish and prove by 15 Dec.

| Idea | Cat | Tech | Design | Impact | Innovation | Total /20 | 3-day risk |
|---|---|---|---|---|---|---|---|
| A. Standalone trace/jitter analyzer | 4 | 3.5 | 3.5 | 3.5 | 1.5 (7+ live copies) | 12.0 | Medium: trace format + workload learning |
| B. Generic auto-porter only | 4 | 3.5 | 4.0 | 4.0 | 2.5 (5+ live copies) | 14.0 | Medium: loop works, proof scale is the fight |
| C. Master platform, ALL 7–8 modules | 4 | 4.0 if finished | 4.5 if finished | 4.5 | 3.5 | 16.5 theoretical / ~11 realistic | HIGH: 30+ hours of modules; unfinished modules hurt Tech + Design |
| D. POSIX shim library (new epoll/eventfd) | 4/5 | 4.5 | 2.5 | 4.0 | 2.0 (QNX ships -lepoll/-leventfd) | 13.0 / ~10 realistic | EXTREME: semantics bugs, hard demo, duplicates QNX |
| E. DDK driver (Cat 3) | 3 | 5.0 if works | 3.0 | 4.0 (depends on device) | 4.0 | 16.0 theoretical / ~8 realistic | EXTREME: no-driver = no demo |
| F. Single high-value library port | 5 | 3.5 | 3.0 | 4.0 if QNX/robotics tie is real | 2.5 | 13.0 | Low-Medium if library is small; High if gRPC/ROS2 |
| G. NARROW master: one CLI, 3 proven modules + 1 proof port (recommended shape, see §3) | 4 (or 5) | 4.0 | 4.0 | 4.5 | 3.5–4.0 | 16.0–16.5 realistic | Medium: depth over breadth, demo ends with verified tests |

Why G beats C: Judges score Design as "complete, coherent product, not proof of concept" and Tech as "working, non-trivial build/run." Seven half-done modules fail both. Three finished modules with one real library passing tests on QEMU pass both. Breadth is shown by the CLI shape and roadmap; proof comes from depth.

SEC "developer friction" quote: still UNVERIFIED (see 09 doc §6). Do not put it in the submission. Use verified QNX words instead: John Wall "number one driver is growing the ecosystem" + QNX Nov 2026 "no automated way for upstream maintainers to verify builds."

## 3. The combined solution — narrowed to finish (not locked until you approve scope)

One CLI name TBD (avoid "QNX Forge" — a Glama-listed QNXForge MCP entry already exists; pick a fresh name after a GitHub/Devpost search). One command surface. Ship only what you can prove on video.

### Ship in v1 (must all work on camera)
1. `doctor` — host/SDP/QEMU/license check, clear pass/fail + fix steps, `--json` for CI. (Proves setup pain solved. ~2h. Competitors have versions; yours must be faster/cleaner or CI-ready to differ.)
2. `port` — the star. Clone → detect CMake/Meson/Autotools/Make → QNX toolchain file → first qcc build → map errors to documented QNX rules (start with 12–15 verified rules, not 35: -lsocket, -lregex, libregex/libsocket paths, SA_RESTART, IOV_MAX, d_type, _QNX_SOURCE, platform-guard #error, epoll→-lepoll compat, eventfd→-leventfd/self-pipe note, APS-removed warning, io-pkt→io-sock headers) → rebuild loop (max N rounds) → QEMU boot via mkqnximage → deploy → run upstream tests → report (MD/HTML/JSON) + one-patch-per-fix git patches. Stop honestly when a library needs a shim or native rewrite; report it, do not fake pass.
3. `qemu` — boot/deploy/test/shell wrapper (mkqnximage + ssh/scp). This is shared core for `port`, not a separate demo act. (~2h)
4. ONE proof port — a small permissive library with a test suite, checked missing on oss.qnx.com first. Demo = tests pass on QNX QEMU. Report + patches shown. This is the evidence judges remember.

### Ship only if time remains (stretch, do not demo broken)
5. `analyze` — mkifs buildfile linter (io-pkt leftovers, procnto-smp-instr, waitfor mismatch, qconn in prod) OR slog2 severity summary. Pick ONE. (NeutrinoLens/QNXScope already do both; yours must add something, e.g. auto-fix diff.)
6. `migrate` — 7.x→8.0 source scanner (io-pkt/devnp, QNET, removed utilities, APS). Rule-based, report only. Low demo value; include only if `port` rules engine makes it nearly free.
7. `scaffold` — app/driver/port-workspace templates with Makefile + CMake toolchain + QEMU script. Useful, but generic. Stretch only.
8. `trace` — lightweight subcommand ONLY (wrap tracelogger→traceprinter→one-line verdict). Do NOT build a full analyzer; that lane is saturated (§1). Its job is bonus evidence, not the headline. Stretch only.
9. `dashboard` (TUI) — CUT for v1. A TUI eats hours, demos poorly in 3 minutes, and every MCP competitor already has a dashboard. Replace with a clean terminal report + HTML report from `port`. Revisit only after submission.

### Explicitly out for v1
- New epoll/eventfd shim (QNX ships it), DDK driver (Cat 3 risk), gRPC/ROS 2 port, Bazel toolchain, "AI fix suggestions" with no verification. AI may explain a rule; it must not invent a fix that was not compiled and tested.

### Category + bonus strategy (pick one category on the form)
- Submit as Category 4 (Developer Tooling) if headline is the CLI/platform. The proof port inside the repo is supporting evidence.
- Category 5 requires a NEW repo with patches/build files/docs + upstream URL (+ PR if opened) and no fork history. If you headline the port itself, submit as Cat 5 instead. Pick ONE; do not claim both.
- Bonus: choose ONE. Best Codelab ($3,500) fits a host tool ("port X to QNX in 10 minutes"). Best Use of QNX-Specific Tech ($3,500) needs target-side QNX mechanisms (message passing, resource managers, kernel trace) — weak for a pure host CLI. A light `trace` wrapper alone will not beat rtcheck/NeutrinoLens for this bonus. Plan for Codelab; treat QNX-tech bonus as unlikely unless the proof port/driver uses real QNX APIs.

## 4. 3-day plan for the narrowed master (fits deadline)

Day 1 (12 Dec): Prove the base. Install SDP 8.0, boot QEMU (mkqnximage), qcc hello-world on target, ssh/scp round-trip. Then `doctor` + `qemu` wrapper + CLI skeleton. Exit test: one command boots QEMU and runs hello-world on QNX. If this fails, STOP and shrink scope — everything depends on it.
Day 2 (13 Dec): `port` loop on ONE small library. Toolchain gen, error parser, 12–15 rules, rebuild loop, QEMU test run, patches + report. Exit test: library tests pass on QNX QEMU, recorded.
Stretch Day 2 evening: `analyze` OR `migrate` scanner (report only).
Day 3 (14 Dec): Proof-port polish, README with exact QNX evidence files named, LICENSE (MIT/Apache-2.0), codelab tutorial (tested step-by-step), 3-min video (doctor → port → QEMU tests pass → report/patches). Submit draft on Devpost.
15 Dec morning: Final check + submit BEFORE 2:00 pm ET (target 11:00 am ET). No new features.

Demo script (narrow): 0:00 problem (porting QNX builds break same ways) → 0:20 doctor pass → 0:40 port starts on named library, errors shown → 1:30 auto-fixes + rebuild → 2:00 QEMU boots, upstream tests run/pass → 2:30 report + patches + upstream PR link → 2:50 close. Every claim on screen must be real output.

## 5. Proof checklist before you call it "master"
- [ ] qcc build for x86_64 QNX 8.0 shown (not gcc on host)
- [ ] QEMU boot + deploy + test exit code shown
- [ ] Upstream test count stated honestly (pass/fail/skip)
- [ ] Patches are per-fix and apply cleanly (patch -p1)
- [ ] Name search: GitHub + Devpost have no same-name clash
- [ ] Repo public + LICENSE visible; build/run instructions with QNX version/target/toolchain
- [ ] Video <3 min, public YouTube, QNX running on screen
- [ ] Category extras ready (Cat 5: upstream URL + PR URL; Codelab: tutorial URL)

## 6. Sources
- rtcheck: https://github.com/Emart29/qnx-rtcheck
- QNXScope: https://devpost.com/software/qnxscope
- qnx-porter: https://pypi.org/project/qnx-porter ; qnx-port-doctor: https://github.com/aleksejsgx/qnx-port-doctor ; qnx-mcp: https://github.com/manvendersingh21/qnx-mcp ; qnxscout: https://github.com/coledemole52/qnxscout
- QNX shim docs + compat libs: https://www.qnx.com/developers/docs/qnxeverywhere/com.qnx.doc.qpg/topic/sysarch_Create_shim.html ; https://github.com/qnx-ports/build-files/blob/main/ports/epoll/README.md ; https://github.com/coledemole52/qnxscout/blob/main/docs/RULES.md
- QNX agent skills (shim tradeoffs, APS): https://github.com/qnx/qnx-agent-skills/blob/main/skills/qnx-platform-facts/SKILL.md
- ivshm driver: https://devpost.com/software/ivshm-qemu-ivshmem-driver-for-qnx-8-0
- Ionotify: https://www.qnx.com/developers/docs/8.0/com.qnx.doc.neutrino.lib_ref/topic/i/ionotify.html

Status: COMBINED IDEA RATED. Scope recommendation is §3 narrow master. Nothing is locked until you approve §3 ship list and answer: SDP/QEMU working today? Pick the proof library (small, missing on oss.qnx.com, has tests).
