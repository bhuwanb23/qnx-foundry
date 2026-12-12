# Research Cats 3, 4, 5 — Verified, No Idea Locked

Date: 12 Dec 2026. Deadline: 15 Dec 2026, 2:00 pm ET.
Scope: ONLY Category 3 (Low-level Software), Category 4 (Developer Tooling & Host Tools), Category 5 (Open-Source Contribution & Ports). User is a software engineer. No idea is locked in this doc.

Purpose: Check the pasted research against live QNX sources. Mark each claim: VERIFIED / PARTLY / NOT FOUND. Show where real gaps still exist. Show where the space is already crowded.

## 1. What QNX says matters (verified)

| Claim (from pasted text) | Verdict | Evidence |
|---|---|---|
| "Reduction of developer friction" is a QNX strategic pillar in SEC 10-K | PARTLY — exact 10-K wording NOT FOUND in this search. Treat as unverified quote. Do not quote it as fact to judges. | Search returned QNX product/press pages, not the 10-K text. |
| John Wall: #1 driver of QNX Everywhere is growing the ecosystem | VERIFIED | Interview, 29 Jan 2025: "The number one driver for QNX Everywhere is growing the ecosystem." QNX also opening kernel-adjacent parts: networking stack, driver frameworks. URL: https://www.thirdlawreaction.com/qnx-everywhere-interview |
| Goal: get QNX into upstream projects, not keep forks | VERIFIED (strong) | QNX codelab (Approved Guidelines v1.2): "Upstreaming QNX code: contributors upstream the code that makes the tool work on QNX... The QNX team does not do the port." Then PR APKBUILD recipe to qnx-ports/aports. URL: https://qnx.github.io/codelabs/qnx-oss-self-hosted-contribution-guidelines/index.html |
| SDP 8.0 is the baseline for all future QNX OS/Hypervisor | VERIFIED | SDP 8.0 page: "forms the baseline for all future QNX OS and Hypervisor products." URL: https://blackberry.qnx.com/en/products/foundation-software/qnx-software-development-platform |
| QNX Everywhere license count has grown fast | VERIFIED | Jan 2026 press: 12,000+ licenses, 80 university MoUs in India. Nov 2026 hackathon launch: 30,000+ licenses, 24,000+ students. URLs: https://qnx.software/en/press-release/2026/qnx-everywhere-expands-global-developer-ecosystem-through-education-innovation-and-open-collaboration and https://qnx.software/en/press-release/2026/qnx-launches-global-developer-hackathon |
| Expansion beyond automotive (robotics/medical/industrial, "physical AI") | VERIFIED | QNX three pillars, Sep 2026: (1) core automotive, (2) Alloy Kore middleware/OS, (3) physical AI — robots, medical, industrial. URL: https://www.bnnbloomberg.ca/investing/investor-outlook/2026/09/24/investor-outlook-blackberry-raises-forecast-on-software-growth and May 2026 CIBC transcript (80% automotive today). |
| New design wins on SDP 8.0, royalty backlog record | VERIFIED | 20 Oct 2026: backlog >$1.2B, driven by SDP 8.0 adoption + first Alloy Kore design win. URL: https://qnx.software/en/press-release/2026/blackberry-qnx-royalty-backlog-exceeds-1-2-billion |
| OSS catalogue is large | VERIFIED, bigger than pasted text said | oss.qnx.com live: ~878 projects, ~2,881 packages, 14,725 builds. Nov 2026 blog says 2,500+ packages. Do NOT say "only a few hundred." URLs: https://oss.qnx.com/ and https://qnx.software/en/blog/2026/northern-tech-contributes-to-qnx-open-source |

Key trend signal for us: QNX opened public contribution. As of 24 Nov 2026, partners/customers can submit PRs to QNX Ports (adapt recipe, resolve deps, verify, PR). Northern.tech Mender 5.2.0 is the example. This is recent (Nov 2026) and directly matches Category 5 and the hackathon. Source above.

## 2. Category 3 — Low-level Software: real pains (verified)

Category rule reminder: BSP components or device drivers built with QNX Driver Development Kit (DDK). Must show real QNX driver code/build.

| Pain | Verdict | Evidence |
|---|---|---|
| io-pkt replaced by io-sock; devnp-* → devs-*, mods-* | VERIFIED (official migration docs) | https://www.qnx.com/developers/docs/8.0/com.qnx.doc.qnxsdp.migration/topic/bsps.html and bsp_support.html, migrate_from_io-sock_71.html |
| 7.1→8.0 breaks builds: io-sock dir removed (LIBVPATH/EXTRA_INCVPATH), old binaries cannot run, networking utilities removed (telnet/ftp/inetd/dhclient/autoipd/rtsold), use SSH/SCP | VERIFIED | Same migration pages above. |
| io-sock drivers use FreeBSD APIs; headers in usr/include/devs; do not include QNX headers directly; if_setstartfn deprecated | VERIFIED | https://www.qnx.com/developers/docs/8.0/com.qnx.doc.neutrino.io_sock/topic/native_drvr.html |
| Network driver crash kills your debug path (debugger often over network; stall while holding mutex) | VERIFIED as a real cited pain (Pebble Bay, 2019; still cited in QNX driver contexts) | https://pebblebay.com/qnx-network-driver-development |
| e1000/io-pkt-v4 hangs under load, unresolved after costly support (forum report) | VERIFIED as forum report; dated (pre-8.0 stack). Use as context, not as 8.0 proof. | OpenQNX forum, 6 Nov 2024 thread: https://forums.openqnx.com/t/topic/47580 (also: loss of qtalk after 29 years of serial-driver work; qtalk removed in 8.0). |
| Removed utilities people miss (qtalk, QCP, textto) | VERIFIED (forum). Small but real. | Same forum URL. |
| "Bazel cannot build DDK/io-sock modules (no kernel personality)" | NOT FOUND as stated in this search. Bazel pain is real but different: issue is pulling SDP + toolchain resolution (see Cat 4). Do not claim the kernel-personality line without a source. | Eclipse SCORE issues below (Cat 4). |
| ROS 2 / gRPC have no QNX port | NOT VERIFIED in this search. Do not claim. oss.qnx.com search for "ros2" returned catalogue counts; no confirmed port status found. Check oss.qnx.com and qnx-ports before using this claim. | https://oss.qnx.com/?search=ros2 |

Cat 3 opportunity note (not a locked idea): The verified, narrow gaps are (a) 7.1→8.0 BSP/io-sock migration is manual and error-prone, (b) driver debug dies with the network stack, (c) missing small serial/console utilities. A Cat 3 entry needs real driver/BSP code — high skill bar in 3 days for a general software engineer. See risks in §5.

## 3. Category 4 — Developer Tooling: real pains + crowded field (verified)

### 3.1 Pains

| Pain | Verdict | Evidence |
|---|---|---|
| Porting breaks on same Linux-isms repeatedly: SA_RESTART, IOV_MAX, d_type missing; sockets in libsocket, regex in libregex, inotify in libfsnotify; forkpty in <unix.h>; epoll/eventfd/timerfd via compat libs; #if chains with #error; CMake only knows Linux | VERIFIED (multiple live tools cite same list) | qnxscout README: https://github.com/coledemole52/qnxscout ; qnx-port-doctor tutorial/log: https://github.com/aleksejsgx/qnx-port-doctor |
| Measured API gaps in SDP 8.0 (present vs missing list in pasted text) | PARTLY VERIFIED. Missing list (epoll, eventfd, timerfd, signalfd, prctl, memfd_create, etc. via compat) matches tool docs. Exact "measured on SDP" table NOT independently re-measured here. Use tool-cited lists, not the pasted table, in any submission. | ntoscout Devpost + qnx-mcp README (36 rules). |
| qcc/ld stop at first failing stage → many fix rounds | VERIFIED in substance (port-doctor, qnxscout describe one-error-at-a-time loop) | URLs above. |
| APS (Adaptive Partitioning) removed in 8.0; AI agents still suggest 7.x APS | VERIFIED (qnx-mcp states this explicitly as a motivation) | https://github.com/manvendersingh21/qnx-mcp |
| No automated way for upstream maintainers to verify QNX builds | VERIFIED — QNX's own words, Nov 2026 | QNX blog 23 Nov 2026: "Currently, there is no automated way for the upstream maintainers to verify if the build succeeds..." https://qnx.software/en/blog/2026/setting-up-qnx-build-pipelines-in-open-source-repositories |
| Bazel + QNX 8.0 toolchain friction (SDP pull, glob paths, rustc+cargo+cc toolchain) | VERIFIED | Eclipse SCORE #1497 (Jul–Sep 2025) and #96 (Nov 2025, "glob didn't match anything"): https://github.com/eclipse-score/score/issues/1497 |
| Debug evidence split across .kev, mkifs .build, pidin, slog2info | VERIFIED | NeutrinoLens codelab, 5 Dec 2026: https://dev.to/l_vminhkhang_9dd96560/qnx-80-debugging-codelab-catching-binary-kev-priority-inversions-io-pkt-migrations-and-pidin-2ch6 |
| Developer Desktop slow/black screen; UTF-8 egrep differences | NOT FOUND in this search. Drop unless sourced. | — |

QNX's own Nov 2026 CI recipe (important): store SDP as archive (oras → GHCR) or custom Docker image (private package), needs ".qnx" license folder or license check fails, GitHub token with read:package, QEMU via mkqnximage + scp/ssh test run. Example: qnx-ports/epoll build-qnx.yml. This means "qnx-ci" as a generic idea is partly solved by QNX itself — differentiation must be real (see §4).

### 3.2 Existing live competitors in Cat 4 (verified — this space is CROWDED)

| Tool | Real qcc? | Boots QEMU + tests? | Stated limits (author's own words) | Source |
|---|---|---|---|---|
| ntoscout (Devpost, 28 Nov 2026) | NO — supporting text: no SDP on aarch64 host; SDP host tools x86_64 + myQNX sign-in; generated files + gw_qnx.c NOT compiled with qcc. Linux example builds with gcc. | No | Static scan only; ~3x grep flag rate; pattern-based link plan | https://devpost.com/software/ntoscout |
| qnx-port-doctor (GitHub) | YES — build with qcc (make/CMake/autotools); run boots QEMU quickstart, ssh copy, run. | YES (jq 509/522 tests; cJSON 18/18; libuv 24/26; tmux works) | Checklist loop; SARIF output; honest porting log | https://github.com/aleksejsgx/qnx-port-doctor |
| qnx-porter (PyPI 0.1.0, 13 Nov 2026) | YES — SDP 8.0 build 141, qcc 12.2.0 | YES — own tests on QNX 8.0 x86_64 QEMU; campaign 12 Nov 2026: 61 libs, rules only, no LLM | Claims 57/61 built, 1332/1366 tests pass (author-reported; verify scale yourself before citing) | https://pypi.org/project/qnx-porter |
| qnx-mcp (GitHub, 29 Nov 2026) | YES — live toolchain/target tools | YES — verify_live 29/29, demo_port_loop 30/30 on QEMU 2 Dec 2026 (author-reported) | MCP server for AI agents; 36 rules; APS-removed trap noted | https://github.com/manvendersingh21/qnx-mcp |
| qnxscout (GitHub, 5 Nov 2026) | Scan needs NO SDP; can verify if SDP present | No (scanner) | Surfaces patterns before first build; compile/target test still needed. Benchmarks against qnx-ports/aports snapshot (721 pkgs, 396 patches). | https://github.com/coledemole52/qnxscout |
| NeutrinoLens (5 Dec 2026) | N/A (host diagnostic) | N/A | .kev decoder, 16-rule mkifs auditor, pidin/slog2 deadlock correlator, MCP server, Web Studio; 36/36 own tests | https://github.com/khanglvm/neutrinolens/releases/tag/v1.0.0 |
| resfuzz (GitHub) | YES — SDP 8.0 qcc gcc 12.2.0 | YES — mkqnximage QEMU x86_64 from Linux host | Fuzzes resource managers via message passing. Cat 4 entry. | https://github.com/itulo/resfuzz |

Correction to pasted text: names/claims like "portwright", "crosscheck (14/50)", "qnx-build-doctor small demos", "NeutrinoLens/QNX-Lens" — PARTLY found (NeutrinoLens is real; others not confirmed in this search). Do not cite competitor stats you cannot link. The verified point stands: at least 6 live tools already do scan→fix→build→QEMU-test in whole or part. A generic "auto-porter" will look like a copy unless it has a sharp, provable difference.

## 4. Category 5 — OSS Contribution & Ports: real state (verified)

- Catalogue: oss.qnx.com ~878 projects / ~2,881 packages / 14,725 builds (live count fluctuates). qnx-ports org: 249 repos; aports has 258 open PRs (4 Dec 2026); build-files has 40 open / 304 closed PRs. Activity is live and high-volume.
- Contribution path (official codelab v1.2): (1) upstream QNX code into the tool's own repo; (2) PR APKBUILD recipe to qnx-ports/aports; (3) QNX reviews, publishes APK. For cross builds, recipes live in qnx-ports/build-files. Devpost hackathon Cat 5 rule still applies: NEW repo in submission period with patches/porting layer + QNX build files + instructions + docs; link upstream by URL; do NOT submit a fork. Both paths can be shown together (hackathon repo + aports/build-files PR) — confirm on Devpost form.
- "Most libraries don't build on QNX" — too broad now. 2,500+ packages exist. The gap is specific libraries, test coverage, and upstream CI verification (QNX blog above), not total absence.
- High-value port candidates from pasted text (gRPC, ZeroMQ, ROS 2 rclcpp, Mosquitto, OpenTelemetry) — NONE confirmed missing in this search. Before picking any: search oss.qnx.com + qnx-ports + upstream issues (e.g. spdlog #2162, paho.mqtt.c #1558 style). A 3-day port of gRPC/ROS 2 is very high risk. A small, permissively licensed library with a test suite is the realistic Cat 5 shape.
- Upstream issues exist (tokio #8178, May 2026: LOCAL_PEEREID/SO_PEERCRED absent in SDP 8.0 headers — a concrete, small, upstreamable fix). This is the shape of a good Cat 5 micro-contribution.

## 5. What this means for a software engineer in ~3 days (evidence, not a pick)

Deadline reality: today 12 Dec, submit by 15 Dec 2:00 pm ET. QEMU path must work on day 1.

| Cat | Fit for general software engineer | Main risk |
|---|---|---|
| 3 Low-level | LOW unless you already write QNX drivers/DDK. Needs real driver/BSP code. | No working driver in 3 days = failed demo. Bonus "QNX-specific tech" is natural here but unreachable if it does not build. |
| 4 Tooling | HIGH skill fit (Python/Go/shell, CI, parsers). BUT market is crowded (6+ live tools). | Duplicate-tool rejection by judges (?, Stage 2 Innovation). Must prove a gap the verified competitors do not cover — e.g. verified upstream PR generation, Bazel toolchain fix, upstream CI for maintainers (QNX's own Nov 2026 gap), or .kev/pidin/slog2 correlation beyond NeutrinoLens. Generic scan→fix loop is taken. |
| 5 Ports | MEDIUM-HIGH if library is small with tests. Directly matches QNX's Nov 2026 open-contribution push. | Picking a huge library (gRPC/ROS 2) or one already ported. Must be a NEW hackathon repo (not a fork) + upstream/PR links. |

Bonus alignment (verified rules): Best Codelab ($3,500) needs a tutorial made in the submission period, URL in designated field, need not be tied to main project. Best Use of QNX-specific Technologies ($3,500) needs real creative use (message passing, resource managers, etc.) — a pure host scanner rarely qualifies; a target-side component, driver, or QEMU test harness does. One project can win at most 1 bonus (see 01-HACKATHON-RESEARCH.md §7).

## 6. Corrections to pasted research (summary)

1. Drop: "developer friction in SEC 10-K" quote (unverified here); "Bazel kernel personality" line (unfound); "Desktop slow/black screen" (unfound); unverified competitor stats (portwright/crosscheck numbers).
2. Fix scale: OSS catalogue is ~2,500+ packages / ~878 projects, not tiny. "524 ports" (openqnx) is a different count — do not mix.
3. Fix crowding: auto-porting is NOT empty. qnx-porter reports 61-library campaign; qnx-port-doctor/qnx-mcp/resfuzz are live-verified (author-reported). Differentiation must be specific and provable.
4. Add (missed by pasted text): QNX opened public Ports PRs (24 Nov 2026); QNX published its own GitHub Actions CI recipe (23 Nov 2026) and admits upstream maintainers have no automated verification; APS removed in 8.0 breaks AI-generated QNX code; tokio-style missing-header micro-fixes are real upstreamable Cat 5 wins.
5. Pasted prize math, dates, judging criteria in earlier docs remain correct (see 01-HACKATHON-RESEARCH.md).

## 7. Open questions before any lock (answer these first)

- [ ] Can we boot QNX 8.0 in QEMU and run qcc today? (x86_64 host? SDP downloaded?) Owner: ______
- [ ] Pick a SHORTLIST library for Cat 5 and check oss.qnx.com + qnx-ports + upstream issues — is it truly missing?
- [ ] If Cat 4: name the ONE gap verified competitors do not do. Write it in one sentence. If you cannot, do not build a generic porter.
- [ ] If Cat 3: who on the team has written a QNX driver before? If nobody, drop Cat 3.
- [ ] Which bonus do we target (Codelab vs QNX-specific tech)? We can win at most one bonus per project.
- [ ] Representative for Devpost submission: ______

## 8. Sources

- QNX Everywhere interview (John Wall): https://www.thirdlawreaction.com/qnx-everywhere-interview
- QNX OSS contribution codelab: https://qnx.github.io/codelabs/qnx-oss-self-hosted-contribution-guidelines/index.html
- QNX build pipelines blog (23 Nov 2026): https://qnx.software/en/blog/2026/setting-up-qnx-build-pipelines-in-open-source-repositories
- Northern.tech / Ports open (24 Nov 2026): https://qnx.software/en/blog/2026/northern-tech-contributes-to-qnx-open-source
- oss.qnx.com catalogue: https://oss.qnx.com/
- qnx-ports org / aports / build-files PR counts: https://github.com/orgs/qnx-ports/repositories , https://github.com/qnx-ports/build-files/pulls
- io-sock migration + BSP docs: https://www.qnx.com/developers/docs/8.0/com.qnx.doc.qnxsdp.migration/topic/bsps.html
- Pebble Bay driver debugging: https://pebblebay.com/qnx-network-driver-development
- OpenQNX forum (qtalk, e1000 history): https://forums.openqnx.com/t/topic/47580
- Competitors: ntoscout https://devpost.com/software/ntoscout ; qnx-port-doctor https://github.com/aleksejsgx/qnx-port-doctor ; qnx-porter https://pypi.org/project/qnx-porter ; qnx-mcp https://github.com/manvendersingh21/qnx-mcp ; qnxscout https://github.com/coledemole52/qnxscout ; NeutrinoLens https://github.com/khanglvm/neutrinolens ; resfuzz https://github.com/itulo/resfuzz
- Bazel friction: https://github.com/eclipse-score/score/issues/1497
- tokio missing headers: https://github.com/tokio-rs/tokio/issues/8178

Status: RESEARCH ONLY. No idea selected. Next step is your answers to §7.
