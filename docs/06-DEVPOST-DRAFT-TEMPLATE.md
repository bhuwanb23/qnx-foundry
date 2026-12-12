# Devpost Draft Template — Copy, Fill, Paste

Replace every [bracket]. Keep claims true. Name real files/commands only.

## Project name

[Short clear name — max a few words]

## Category (choose one)

[ ] Robotics & Medical
[ ] Automotive & Mobility
[ ] Low-level Software
[ ] Developer Tooling & Host Tools
[ ] Open-Source Contribution & Ports

## Tagline (one sentence)

For [user], [Project] [does X] so that [result], using QNX 8.0 [named mechanism].

## What it does

[Project] lets [user] [core action]. Flow: (1) [input]. (2) [QNX processing]. (3) [output].
Main features:
- [Feature 1]
- [Feature 2]
- [Feature 3]

## Why QNX 8.0

This problem needs [real-time deadline / safety separation / reliable message passing / driver hosting — pick truth only].
On QNX 8.0, [specific mechanism you use, for example: separate supervisor process checks worker heartbeats by message passing every __ ms and faults after __ ms].
Without QNX, [what fails or becomes unsafe/slow/non-deterministic].

QNX evidence in this repo:
- Code: [path/to/file — function/class]
- Build: [path/to/QNX buildfile/config]
- Run proof: [video timestamp __:__ shows ...]
Target: [QEMU / Raspberry Pi 5 / board]. QNX SDP 8.0. Toolchain: [exact name/version if known].

## Build and run

Prerequisites: QNX SDP 8.0 (QNX Everywhere), [target/QEMU setup step].
Build:
```
[paste exact commands you tested]
```
Run:
```
[paste exact commands you tested]
```
Expected output: [what success looks like, word for word if possible]

## New work in this hackathon

[ ] Created new between 2 Nov and 15 Dec 2026.
[ ] Existing project significantly updated: added/changed [list] during the period.

## Ports only (delete if not ports)

Upstream project: [URL]
Our new repo (created in submission period): [URL]
Pull request (if opened): [URL or "none"]
Porting layer/patches: [paths]. QNX build files: [paths]. Docs: [paths].

## Bonus entries (delete if not entering)

- Best Use of QNX-specific Technologies: We use [mechanism 1] in [file] and [mechanism 2] in [file], shown at video [time]. [One sentence why it matters.]
- Best Codelab/Tutorial URL: [URL] — teaches [one QNX 8.0 task], tested on [date/target].

## Limits (honest)

[Simulation only / QEMU only / synthetic data / hardware limits. State them plainly.]

## Links

- Repository: [public URL]
- Demo video (YouTube, under 3 min): [URL]
- Tutorial (optional): [URL]

## Team

[Names/roles. Representative: ______]
