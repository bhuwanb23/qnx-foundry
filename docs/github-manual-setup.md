# GitHub manual setup — Phase 0 checklist

What code can do is done in the repo. These GitHub-UI steps need the
account owner. Do them in order; tick each box with date + initials.

Repo facts (verified 12 Dec 2026): public repo
`bhuwanb23/qnx-foundry` on `main` (renamed from `forge`);
name confirmed free before rename.

Status after Phase 0 push: A and B and C are done (see ticks).
D (project board), Arctic Vault, and website (Phase 13) stay manual.

## A. Repository (spec 0.1)

- [x] Rename repo `forge` → `qnx-foundry` (done 12 Dec 2026 via `gh repo rename`;
      GitHub redirects old URLs. Local remote updated.)
- [x] Description: *The Missing Developer Platform for QNX 8.0* (done)
- [x] Topics: `qnx`, `embedded`, `developer-tools`, `rust`, `porting`,
      `qnx8`, `rtos`, `hackathon` (done, verified by `gh repo view`)
- [x] Settings → Features: enable Issues, Discussions, Projects;
      disable Wiki. (done via API: has_issues/has_discussions/
      has_projects=true, has_wiki=false)
- [ ] Settings → General: enable "Preserve this repository" (Arctic Vault).
- [ ] Website field: set to the Codelab URL in Phase 13.

## B. Branches and protection (spec 0.1.3, 0.4.7)

- [x] Create `develop` branch from `main` (done, pushed).
- [x] Settings → Branches → protect `main`: require PR, require status
      checks (the 7 CI jobs) before merge. (done via API;
      enforce_admins=false so the solo owner can still push fixes.
      First runs on main + develop: success. `develop` protection optional.)

## C. Labels (spec 0.8.3)

Create: `phase-0` … `phase-17`, `fix-rule`, `bug`, `enhancement`,
`documentation`, `good first issue`, `help wanted`, `qnx-7-to-8`,
`linux-porting`, `qemu`, `dashboard`, `ci`.
Status: done 12 Dec 2026 via `gh label create --force` (all verified
in `gh label list`; defaults bug/enhancement/documentation/etc. kept).
(Templates already set default labels: bug_report → bug,
feature_request → enhancement, new_fix_rule → fix-rule.)

## D. Project board (spec 0.1.5)

- [ ] New Projects v2 board, table view. Columns: Backlog → In Progress →
      Review → Done. One epic card per Phase (0–17) from
      `docs/plan/master_plan.md`, sub-cards per sub-phase.
  Note: the `gh` token in this environment lacks the `project` scope, so
  the board is a manual UI step.

## E. Owner fixes before public release

- [ ] LICENSE/NOTICE: replace `Bhuwan` with the full legal copyright name.
- [ ] SECURITY.md / CODE_OF_CONDUCT.md: replace contact email with a
      monitored inbox.
- [ ] Gate Q3: confirm `qnx-foundry` is also free on Devpost gallery.

## F. After first CI run

- [ ] Confirm the README CI badge is green; if red, fix from the Actions log.
- [ ] Pin the repo on the profile (optional, looks professional).
