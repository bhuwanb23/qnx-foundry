# Open Questions — Gates Before Code

Rule: do not start code until Q1–Q3 are answered with proof. Q4–Q6 can run in parallel with docs.
Write answers with date + owner. Link evidence (screenshot, log, URL).

## Q1 — Base proof (GATE) ⛔

- [ ] SDP 8.0 installed? Version/build: ______
- [ ] QEMU boots (x86_64 and/or aarch64)? Command used: ______
- [ ] `qcc` hello-world builds and runs on QNX target? Exact command + output: ______
- [ ] SSH/SCP to QNX guest works? Host/target arch: ______

Done when: one clean run logged. Owner: ______ Date: ______

## Q2 — Proof library (GATE) ⛔

Pick 2–3 small, permissive-licence libraries WITH tests. For each, check:
- [ ] Missing on oss.qnx.com? Search result/URL: ______
- [ ] Missing in qnx-ports (build-files/aports)? ______
- [ ] Upstream issue/PR for QNX exists? ______
- [ ] Test command known (ctest / make check / test binary)? ______
- [ ] Licence allows Apache-2.0 repo patches? ______

Chosen proof library: ______ Upstream URL: ______ Test count expected: ______

## Q3 — Name check (GATE for repo) ⛔

- [ ] `qnx-foundry` free on GitHub? ______
- [ ] `qnx-foundry` free on Devpost gallery? ______
- [ ] Binary name `foundry` has no clash in demo path? ______

Fallback names: qnxctl / qnx-devkit. Owner: ______

## Q4 — Team

- [ ] Names + skills (Rust? C? QNX/QEMU?): ______
- [ ] Representative (Devpost submitter): ______
- [ ] Who owns video + codelab? ______

## Q5 — Rust QNX target try (roadmap, not gate)

- [ ] `rustc --version` + targets installed? ______
- [ ] Hello example cross-built for `x86_64-pc-qnx`? Runs on QNX? ______

Claim only if tested. Tier 3 = may fail. Record honest result.

## Q6 — Codelab bonus

- [ ] Tutorial title/task picked? (“Port <library> to QNX 8.0 with Foundry”)
- [ ] Steps tested end-to-end by a second person? ______
- [ ] URL field ready for Devpost? ______

## Blocked until gates pass

- File-by-file code architecture (next doc, number 15 when started)
- Repo creation, Cargo workspace, any source code
- Devpost draft with final claims
