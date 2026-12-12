# Idea Picker — Pick One Fast

Use this on Day 1. Brainstorming only. No code yet.
Score each idea 1–5. Pick the highest total that you can demo in QEMU or as a host tool in 2 days.

Scoring: QNX fit (why QNX 8.0 is needed) + Demo speed + Judge clarity + Your skill fit.
Max = 20. Do not pick an idea you cannot explain in one sentence.

## Rule to judge every idea

Ask: "If I remove QNX, does the demo still make sense?"
- If yes, the QNX story is weak. Fix it or drop it.
- Good answer: "Without QNX real-time/safety/message-passing, this fails or is unsafe."

---

## Category 4 — Developer Tooling & Host Tools (safest in 3 days)

### Idea A: QNX Project Doctor
- One-line: A host CLI tool that checks a QNX 8.0 project and reports errors before build.
- User: QNX developer who is new to SDP 8.0.
- QNX proof: It inspects real QNX buildfiles, toolchain paths, and target config; runs cross-build commands.
- Demo (under 3 min): Run tool on a broken sample → it finds 3 errors → fix → build passes for QEMU target.
- Why judges may like it: Clear user, useful, easy to verify. Design = simple report with fix hints.
- Risk: Must truly work on a real QNX project. Do not fake checks.

### Idea B: QNX Log Lens
- One-line: A host tool that reads QNX target logs and sorts faults by time and severity.
- User: Developer debugging a target that stops or misses deadlines.
- QNX proof: Parses QNX slog/kernel/kernel-event style output you actually capture from QEMU/target (use only formats you can prove).
- Demo: Feed a sample log with a fault → tool shows timeline + likely cause.
- Risk: If AI is added, ground it in log facts. Do not invent causes unsupported by the log.

Pick A or B if your strength is desktop tools/scripts and you have weak QNX native experience.

---

## Category 5 — Open-Source Contribution & Ports

### Idea C: Port a tiny open-source tool to QNX 8.0 in QEMU
- One-line: Take a small, permissively licensed open-source C tool/library and build/run it on QNX 8.0 in QEMU.
- User: QNX developer who wants that tool on QNX.
- QNX proof: New repo (made in submission period) with QNX buildfiles, patches/porting layer, build/run docs. Upstream linked by URL. No fork history.
- Demo: Build upstream tool for QNX target → run it in QEMU → show output.
- Risk: Pick SMALL. A huge project will not port in 2 days. Check upstream license.
- Bonus angle: Add a short QNX codelab for your port (Best Codelab bonus $3,500).

Pick C only if you find a tiny tool on Day 1 and it builds on QEMU quickly.

---

## Category 2 — Automotive & Mobility

### Idea D: Deadline Guardian for a Simulated Vehicle Function
- One-line: A QNX-native supervisor that watches a simulated vehicle task and flags missed deadlines.
- User: Automotive software tester for software-defined vehicles.
- QNX proof: Real-time threads with priorities/deadlines, message passing between worker and supervisor, fault detection and safe reaction (log + safe-state output).
- Demo: Simulate normal run → inject a delay/fault → supervisor detects it within a set time → safe action shown.
- Risk: Must be simulated honestly. Label it "simulation" in video/text. Do not claim real car testing.

### Idea E: Fleet/Event Recorder for QEMU Vehicle Sim
- One-line: A QNX app that records timestamped vehicle-sim events and exports a clean report.
- QNX proof: Time-stamped real-time logging, separate recorder process so logging does not block the worker.
- Demo: Run sim → events recorded → report shows order/timing proof.

Pick D/E only if you can run QNX native code in QEMU by end of Day 1.

---

## Category 1 — Robotics & Medical

### Idea F: Safe Stop Supervisor for a Simulated Robot Arm/Mobile Robot
- One-line: A QNX supervisor that monitors a simulated robot task and forces a safe stop on timeout/fault.
- QNX proof: Independent supervisor process/thread, watchdog-style checks, message passing, priority separation.
- Demo: Normal motion profile → inject fault/delay → supervisor stops motion and raises alarm in video.
- Safety note: Simulation only. Say clearly: "Simulated robot in QEMU; not a medical device."

### Idea G: Medical-Device-Style Alarm Monitor (Simulation)
- One-line: A QNX monitor that tracks simulated vital-sign streams and raises alarms on missed/stale data.
- QNX proof: Periodic sampling with deadlines, stale-data detection, alarm state machine.
- Demo: Normal stream → stale/faulty stream → alarm triggers on time.
- Ethics note: Use synthetic data only. Never claim clinical use. Label as educational simulation.

Pick F/G only with a credible safety story and honest simulation labels.

---

## Category 3 — Low-level Software

### Idea H: Simple QNX Driver / Resource Manager Demo
- One-line: A small driver/resource-manager that exposes a simulated device service to other QNX processes.
- QNX proof: Strongest possible — real QNX driver/resource-manager code, client talks via QNX mechanisms.
- Demo: Client request → resource manager handles it in QEMU → response shown.
- Risk: Highest build risk in 3 days. Only pick if you already know QNX drivers/DDK. Otherwise this is a trap.

Do not pick H as a beginner/novice team unless a mentor proves the path on Day 1 morning.

---

## Bonus prize angles (add only after core works)

1. Best Use of QNX-specific Technologies ($3,500): name one/two QNX mechanisms you truly use and show them in video (for example: "worker sends heartbeat by message passing every 10 ms; supervisor faults if no heartbeat in 50 ms").
2. Best Codelab / Tutorial ($3,500): a short, tested tutorial that teaches one QNX 8.0 task (for example "Run your first QNX 8.0 app in QEMU and send a message between two processes"). Must be created in the submission period. Test every step yourself.

## Scoring table (fill today)

| Idea | Category | QNX fit /5 | Demo speed /5 | Judge clarity /5 | Team skill /5 | Total /20 | Decision |
|---|---|---|---|---|---|---:|---|
| A. QNX Project Doctor | Tooling | | | | | | |
| B. QNX Log Lens | Tooling | | | | | | |
| C. Tiny OSS Port | Ports | | | | | | |
| D. Deadline Guardian | Automotive | | | | | | |
| E. Event Recorder | Automotive | | | | | | |
| F. Safe Stop Supervisor | Robotics | | | | | | |
| G. Alarm Monitor (sim) | Medical | | | | | | |
| H. Driver/Resource Mgr | Low-level | | | | | | |

Winner idea: ______________________
Fallback idea (smaller): ______________________
Category (exactly one): ______________________

## Team inputs needed now

Fill these before you lock the idea:

- Team members + skills: ______________________
- Who knows C/C++? Who knows scripts/Python? Who does video/docs? ______________________
- Hardware available? (QEMU only / Raspberry Pi 5 / other QNX board / none) ______________________
- Prior QNX/RTOS experience? (none / some / strong) ______________________
- Representative for Devpost submit (name): ______________________
