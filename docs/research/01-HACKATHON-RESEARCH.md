# QNX Global Hackathon — End-to-End Research

Verified on 12 December 2026 against official Devpost rules, official dates page, and the official QNX press release.

## 1. Quick facts

| Item | Detail |
|---|---|
| Full name | QNX Global Hackathon — "The power to shape the world" |
| Sponsor | BlackBerry Ltd (QNX) |
| Administrator | Devpost, Inc. |
| Format | Online, public |
| Platform | Devpost: https://qnx.devpost.com/ |
| Required platform | QNX 8.0 via QNX Everywhere (free for non-commercial use) |
| Total cash prizes | $50,000 USD |
| Participants seen during research | 4,000+ (Devpost list). Competition is large. |

## 2. Timeline

All times are Eastern Time (ET). EST is used on Devpost dates page.

| Phase | Dates |
|---|---|
| Registration + Submissions | 2 Nov 2026, 11:00 am ET — 15 Dec 2026, 2:00 pm ET |
| Judging | 15 Jan 2027, 10:00 am ET — 29 Jan 2027, 5:00 pm ET |
| Public community voting | 15 Jan 2027, 10:00 am ET — 29 Jan 2027, 5:00 pm ET |
| Winners announced | On or around 4 Feb 2027, 2:00 pm ET |

Plan for the worst case: submit at least 3 hours before the deadline.
Do not submit in the last minutes. Uploads and Devpost can fail.

## 3. Who can enter

You can enter if:

- You are 18 years or older at time of entry. On the overview page Devpost also says "above legal age of majority in country of residence". Meet both tests to be safe.
- You enter as an individual, a team of eligible individuals, or an organization that already exists and was organized/incorporated at time of entry.
- One person can join more than one team/organization. A team member can also enter alone.
- If you enter as a team or organization, you must name one Representative. That person submits on Devpost for the team.

You cannot enter if:

- You live in, or your organization is domiciled in, a place where US or local law bans entry or prize receipt. Rules name Brazil, Russia, Crimea, Cuba, Iran, and North Korea, and any other country fully sanctioned by US OFAC.
- You are an employee, representative, or agent of BlackBerry/QNX or Devpost, or their immediate family or household member.
- You are a Judge, or a company/individual that employs a Judge.
- Your entry creates a real or apparent conflict of interest, in the sponsor's judgment.
- Your project was developed with financial or preferential support from QNX/Devpost (funding, investment, contract, or commercial license) before the end of the submission period. This can get you disqualified.

No purchase or payment is needed to enter or win.

## 4. What to build

Your project must be a working software project that runs on or targets QNX 8.0. Pick one of two types:

1. QNX-native project — an app, driver, library, or component that runs on QNX 8.0 on any supported target, including QEMU.
2. Host-based tool — a tool on Windows, macOS, or Linux that builds, tests, analyzes, debugs, deploys, or otherwise supports software targeting QNX 8.0.

### 4.1 Categories — choose exactly one on the form

| # | Category | Official meaning (short) |
|---|---|---|
| 1 | Robotics & Medical | Real-time apps where timing, safety, or reliability is critical |
| 2 | Automotive & Mobility | Software-defined vehicle and other mobility apps |
| 3 | Low-level Software | Board-support components or device drivers built with the QNX Driver Development Kit |
| 4 | Developer Tooling & Host Tools | Tools that make building for QNX easier, on host or target |
| 5 | Open-Source Contribution & Ports | Port an existing open-source project to QNX, or contribute upstream to the QNX open-source ecosystem |

Special rule for category 5:

- Make a NEW repository during the submission period (2 Nov — 15 Dec 2026).
- Put your porting work there: patches or porting layer, QNX build files, build/run instructions, docs.
- Reference the upstream project by URL. Do NOT submit a fork. Do not include the upstream full commit history.
- On the form, give the upstream project URL, and your pull request URL if you opened one.

### 4.2 New work rule

- New: created by you between 2 Nov and 15 Dec 2026, OR
- Old project: existed before 2 Nov 2026 but significantly updated after the submission period started.
- If old, explain clearly what you added/changed in the period.

### 4.3 Evidence of QNX use — critical

Your submission must explain how the project uses or supports QNX. Good evidence:

- QNX-specific source code or APIs (for example message passing, resource managers, QNX headers/libraries).
- QNX buildfiles, toolchain files, system images, or config files in the repo.
- A demo video that clearly runs on QNX 8.0 / QEMU / target.
- For host tools: output/features made specifically to build, test, analyze, deploy, debug, or manage QNX 8.0 software.

Rules say POSIX-compatible code, interpreted languages, ports, and host tools remain eligible when the QNX connection is real and clear. Name the exact files, functions, output, or demo moment in your text description so reviewers can verify fast.

Weak evidence that can fail Stage One: only writing "QNX 8.0" in the README with no real QNX build/run proof.

## 5. What you must submit

| # | Item | Requirement |
|---|---|---|
| 1 | Public code repository | GitHub, GitLab, or Bitbucket URL. Public + open source. License file must be detectable/visible at top of repo page (About section). Repo must contain all source, assets, and instructions needed to build and run. Must genuinely build for/run on QNX 8.0. |
| 2 | Category | Choose exactly 1 of the 5 categories. |
| 3 | Build/run instructions | State QNX version (8.0), target (hardware or QEMU), and toolchain used. |
| 4 | Text description | Explain features/functionality, how it uses/supports QNX, and point to evidence files. |
| 5 | Demo video | Under 3 minutes. Judges need not watch beyond 3 minutes. Show the project running on its intended device/target (or host tool working on QNX software). Public on YouTube. Link on the form. No unlicensed trademarks, copyrighted music, or other material without permission. |
| 6 | Category extras | Ports: upstream URL + PR URL if any. Codelab bonus: tutorial URL in the designated field. |

Other submission rules:

- Language: English, or provide English translation of video, text, and instructions.
- Multiple submissions: allowed, but each must be unique and substantially different.
- Original work: must be your/team's original work, solely owned, no IP violation. Open-source use is allowed if you follow its license and build on top of it.
- Third-party SDKs/APIs/data: you must be authorized to use them.
- Access for judging: keep project free and unrestricted for testing until judging ends. Judges may judge from text/images/video only; they are not required to run your code. If your project needs rare proprietary hardware, organizers may ask for physical access.
- Drafts: you can save draft submissions on Devpost before the deadline. After the period ends, you cannot change the submission (but you can keep updating your Devpost portfolio project).
- You may submit more than one entry, but prize stacking is limited (see Section 7).

## 6. Judging and voting

### Stage One — pass/fail screen

Judges check if the project reasonably fits the theme and reasonably uses the required platform/tools (QNX 8.0).

Fail risks: no real QNX connection, no working build, no video, private repo, missing license.

### Stage Two — scored judging (four equally weighted criteria)

Each criterion is 25% in effect. Tie-breaks use the order below, then judge vote.

| # | Criterion | What judges ask |
|---|---|---|
| 1 | Technological Implementation | How well built is it? How effectively does it use QNX 8.0? Real engineering effort and a working, non-trivial build/run on QNX? |
| 2 | Design | Complete, coherent product experience — not just a technical proof of concept. |
| 3 | Potential Impact | A credible, specific real problem in a market QNX serves or wants to serve, and why a real-time base like QNX is the right choice. |
| 4 | Innovation & AI Creativity | Original/non-obvious use of QNX; deep problem understanding; if AI is used, thoughtful integration. |

Practical lesson: the video and text must carry the full story. Judges may not run your code. Show the user flow, the QNX parts, and the result in under 3 minutes.

### Community voting

- 15 Jan — 29 Jan 2027. Highest number of verified votes wins Community Choice.
- Devpost verifies votes and filters manipulation. Do not buy or fake votes.

## 7. Prizes — $50,000 cash total

| Prize | Cash | Winners | Extra |
|---|---:|---:|---|
| Grand Prize (overall) | $10,000 | 1 | "Code the Future" podcast episode; coffee chat with John Wall (QNX CEO) |
| Best of Robotics & Medical | $4,000 | 1 | Coffee chat with QNX senior executive |
| Best of Automotive & Mobility | $4,000 | 1 | Coffee chat with QNX senior executive |
| Best of Low-level Software | $4,000 | 1 | Coffee chat with QNX senior executive |
| Best of Developer Tooling & Host Tools | $4,000 | 1 | Coffee chat with QNX senior executive |
| Best of Open-Source Contribution & Ports | $4,000 | 1 | Coffee chat with QNX senior executive |
| Runner-Up (each of 5 categories) | $2,000 each | 5 | — |
| Honorable Mention | $1,000 each | 3 | — |
| Bonus: Best Codelab / Tutorial | $3,500 | 1 | Tutorial must teach a QNX 8.0 task; made during submission period; URL required. Need not be tied to your main project. |
| Bonus: Best Use of QNX-specific Technologies | $3,500 | 1 | Creative/deep use of QNX features (message passing, resource managers, microkernel services, boot/startup, real-time services, security policies, etc.) |
| Community Choice | No cash listed | 1 | QNX blog/social feature + QNX swag |

Cash math check: 10,000 + (5 × 4,000) + (5 × 2,000) + (3 × 1,000) + 3,500 + 3,500 = $50,000.

Prize stacking (per official summary of rules):

- One project can win at most: 1 overall prize + 1 bonus prize + 1 Community Choice prize.
- It cannot take both bonus prizes.
- If no eligible entry exists for a bonus prize, that bonus is not awarded.

Payout notes: prize goes to the individual, team Representative, or organization as per entry type. Winner must complete tax/eligibility forms if asked. Winner pays taxes/fees; exchange-rate losses are the winner's risk.

## 8. IP and license — read carefully

- You keep ownership of your submission/IP (rules require it to be solely owned by you/team/org).
- By entering, you grant BlackBerry and Devpost a non-exclusive license to use the submission to run/promote the hackathon and publicize results, including name/likeness in promotional material during the hackathon and for 3 years after. Read the full license clause in the official rules before you submit.
- Your code repo MUST be public and open source with a visible open-source license file. Pick a standard license (for example MIT, Apache-2.0, BSD-2-Clause) and add the exact license text/file. Do not submit code you cannot legally open-source.
- Follow all licenses of code/libraries you reuse.

## 9. Tools and resources organizers expect

- QNX Everywhere (free, non-commercial): QNX SDP 8.0, QNX Developer Desktop, and QNX Hypervisor access. Sign up: https://qnx.software/en/developers/get-started/qnx-everywhere
- Official QNX SDP 8.0 Quick Start Guide. Organizers suggest about 45 minutes to run a sample. Do this first.
- QNX sample projects and QNX open-source ports (linked from hackathon Resources page: https://qnx.devpost.com/resources ).
- Targets: QEMU is fully acceptable. Raspberry Pi 5 is explicitly supported. Any QNX-supported board is allowed.
- Help: Devpost Discussions page on the hackathon site. Check Updates and Resources pages before you ask.

Do not assume a tool is allowed just because it is free to download. Check its license for your use.

## 10. Corrections and confirmations vs your pasted text

Your pasted text is largely correct. Verified corrections/additions:

| Topic | Your pasted text | Verified position |
|---|---|---|
| Deadline | 15 Dec 2026, 2:00 pm ET | Correct. Devpost dates page says EST; rules say Eastern Time. Treat as ET. |
| Countries banned | Brazil, Russia, Crimea, Cuba, Iran, North Korea + sanctioned | Correct. Rules add general ban where US/local law prohibits entry/prize. |
| Prizes | Grand $10k; category best $4k; runner-up $2k; honorable $1k ×3; bonuses $3.5k ×2 | Correct. Total cash = $50,000 exactly. |
| Community prize stacking | "1 Overall + 1 Bonus + 1 Community" | Correct, with addition: cannot win both bonus prizes. |
| Bonus codelab must be yours in period | Stated | Correct. Tutorial URL field is required to enter that bonus. Tutorial need not belong to main project (check rules wording on form). |
| Judging | 4 equally weighted | Correct. Add Stage One pass/fail first. Tie-break order = Technological Implementation → Design → Potential Impact → Innovation & AI Creativity, then judge vote (as summarized in secondary guides; rules reserve sponsor discretion). |
| "Best use of QNX-specific Technologies" examples | Message passing, resource managers, etc. | Reasonable interpretation, but rules do not give that full example list in the snippet. Use such features for real; do not claim a feature you do not use. |
| Raspberry Pi 5 | Supported | Correct per overview/resources. QEMU is safest for a 3-day build. |
| "~3 days left" from 12 Dec | Correct | Correct at research time. Deadline is 15 Dec 2:00 pm ET. |
| 18+ rule | 18+ | Rules say 18+; overview says legal age of majority. Satisfy both. |
| IP/license to sponsor | Non-exclusive, promote hackathon | Correct in substance. Read full clause in official rules before submitting. |
| Team Representative | Mentioned | Correct and required for teams/orgs. |

One caution: participant count on Devpost changes daily (seen 2,341–4,534 in different caches during research). Do not rely on a fixed count. Plan as a large, global competition.

## 11. What "good" looks like for judges in 3 days

A winning-shape entry in this short window usually has:

1. One clear user and one clear problem (Impact).
2. A real QNX 8.0 build that runs in QEMU or on a named target (Technological Implementation).
3. At least one real QNX-specific mechanism, named and shown (helps Bonus: Best Use of QNX-specific Technologies).
4. A clean flow a non-expert can follow in video: input → QNX processing → visible output (Design).
5. One fresh twist: a safety check, a timing guarantee, a fault case, or a smart diagnostic (Innovation).

Avoid: a plain Linux app with "QNX" in the README, a video of slides only, a private repo, or a demo that needs rare hardware judges cannot access.

## 12. Official links

- Hackathon home: https://qnx.devpost.com/
- Rules: https://qnx.devpost.com/rules
- Dates: https://qnx.devpost.com/details/dates
- Resources: https://qnx.devpost.com/resources
- Project gallery: https://qnx.devpost.com/project-gallery
- Discussions: https://qnx.devpost.com/forum_topics
- QNX Everywhere signup: https://qnx.software/en/developers/get-started/qnx-everywhere
- QNX launch press release (2 Nov 2026): https://qnx.software/en/press-release/2026/qnx-launches-global-developer-hackathon

Always re-check the Rules and Dates pages on 15 Dec before you submit. Organizers can amend details.
