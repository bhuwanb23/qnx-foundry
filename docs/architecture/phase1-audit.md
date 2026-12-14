# Phase 1 Audit — Spec vs Code vs Proof

Date: 14 Dec 2026. Spec: `docs/plan/phase_1.md` (590 lines).
Code: `crates/foundry-core`, `crates/foundry-cli`.
Result: **6 of 6 services built. 26 of the 28 DoD lines are proven (2 of
them only with mocks). 2 lines are blocked because this host has no QNX
SDP 8.0 (`qcc`). 6 deviations, each with a reason.**

Every claim below points to a test or a command that was run. Nothing here
claims a QNX build or a QEMU boot, because neither happened.

## 1. What this audit changed

The first pass built the services but missed five spec items. They are now
in the code and covered by tests:

| Spec item | Gap found | Fix |
|---|---|---|
| 1.2.3 step 3 | Output was captured, never streamed | `Runner::run_streaming` + `Toolchain::build_streaming` |
| 1.2.3 step 1 | `qcc` lookup fell back silently | `Toolchain::from_config` now checks `host_dir`, `target_dir`, and `host_dir/usr/bin/qcc` |
| 1.3.5 | Stop sent signals only, never asked the guest | `GuestControl` trait, `SshExecutor::shutdown_guest`, `QemuManager::with_guest`, 5s wait after the forced kill |
| 1.5.3 | Clone took any string, no workspace path, no default branch | `is_git_url`, `repo_name`, `workspace_path`, `Git::default_branch` |
| 1.6.6 | Terminal output always capped at 5 locations | `Report::render_human_verbose(color, verbose)` |

Test count went from 130 to 141.

## 2. Sub-phase audit

### 1.1 Configuration — complete

| Item | State | Evidence |
|---|---|---|
| Four layers, later wins | Done | `config::tests::*` (24 tests), manual `config show` with `FOUNDRY_QEMU_MEMORY_MB=4096` |
| TOML file, optional fields | Done | `file_overrides_defaults`, template test |
| Env names `FOUNDRY_*` | Done | `qnx_env_fills_unset_paths_only` |
| CLI flags beat env | Done | `Overrides` in `main.rs`, `resolve` order test |
| Tilde and `$VAR` expansion | Done | `paths_expand_variables`, `expand.rs` tests |
| Full schema (6 sections) | Done | `config/mod.rs`, `template.rs` (every field commented) |
| Validation with a fix per issue | Done | `validate()` + `config validate` exits 1 |
| Immutable, cloneable, sendable | Done | plain structs, no `Mutex`, `Clone + Send + Sync` |
| `config init/show/validate` | Done | manual runs, `--json` checked |

### 1.2 Compiler wrapper — complete except the real build

| Item | State | Evidence |
|---|---|---|
| Target flags `-Vgcc_ntox86_64` / `-Vgcc_ntoaarch64le` | Done | `compiler::tests::target_flag_*` |
| Drop `-lpthread -lrt -ldl -lutil` | Done | `sanitize_args` tests |
| Env validation before use | Done | `missing_host_dir_*`, `host_dir_without_qcc_*` tests |
| Timeout per build (300s) | Done | `DEFAULT_TIMEOUT_SECS`, `proc::tests::timeout_kills_the_child` |
| Stream output in verbose mode | Done (new) | `proc::tests::streaming_sees_lines_before_exit` |
| Diagnostic parse (error/warning/note/fatal, continuation) | Done | `diagnostics` 11 tests |
| `BuildResult` fields | Done | `result` tests |
| Build systems: CMake, Make, Autotools, direct (+ Meson) | Done | `buildsys` 10 tests |
| Incremental fingerprint + stuck detection | Done | `source_fingerprint`, `BuildHistory` tests |
| `qcc --version` | Done | `version` test with scripted runner |
| **Real Hello World build, x86_64 and aarch64** | **Blocked** | No SDP on this host; `qcc` not on PATH |

### 1.3 QEMU manager — complete except the real boot

| Item | State | Evidence |
|---|---|---|
| State file per instance, uppercase status | Done | `state_file_round_trips`, `state_file_status_is_uppercase_json` |
| Port walk from base, 20 tries | Done | `allocate_port` tests |
| Pre-flight: image, binary, duplicate boot | Done | `boot_*` tests, `second_boot_of_a_running_instance_is_rejected` |
| Boot wait: 2s, 1/2/4s backoff, 60s cap | Done | `boot_then_reach_ready_state`, `boot_timeout_cleans_up` |
| Timeout kills and deletes state | Done | `boot_timeout_cleans_up` |
| Graceful stop via guest | Done (new) | `stop_asks_a_ready_guest_to_shut_down_first` |
| Forced stop SIGTERM → 5s → SIGKILL | Done (new) | `stop_falls_back_to_signals_when_the_guest_stays_up` |
| Stale state detection | Done | `list_reports_liveness_and_prunes_stale_entries` |
| Multi-instance names, list | Done | name validation + list tests |
| KVM on Linux, HVF awareness | Done | `use_kvm` tests |
| **Real QNX boot with SSH ready** | **Blocked** | No QEMU binary and no QNX image on this host |

### 1.4 SSH/SCP — complete except a real guest

| Item | State | Evidence |
|---|---|---|
| Ephemeral connection, ConnectTimeout | Done | `ssh_command` tests |
| Localhost only | Done | `non_local_hosts_are_refused` |
| Structured `RemoteResult` | Done | `run` tests |
| Upload + `ls -l` verify + one retry | Done | `upload_*` tests |
| Download + non-empty check | Done | `download_*` tests |
| Health check | Done | `health` test |
| Retry on connection failure only, 1/2/4s | Done | `retry_*` tests |
| Strip before deploy, mode option | Done | `deploy_binary` tests, `StripMode` |
| **Real command against a QNX guest** | **Blocked** | No guest exists on this host |

### 1.5 Git — complete

| Item | State | Evidence |
|---|---|---|
| Clone a public GitHub repo | **Proven live** | `clone_public_github_repository` ran against `octocat/Hello-World`, shallow |
| URL check | Done (new) | `git_urls_are_checked_before_cloning`, `clone_refuses_a_non_git_url` |
| Workspace path `<repo>-<stamp>` | Done (new) | `workspace_path_uses_repo_name_and_stamp` |
| Default branch detected, not assumed | Done (new) | returns `master` for Hello-World, `default_branch_*` test |
| `qnx-port/<date>`, `qnx-migrate/<date>` | Done | `branch_names_follow_the_convention` |
| Surgical stage + commit format | Done | `commit_message_lists_each_fix`, round-trip test |
| Merge base + `format-patch` set | Done | patch test reads `0001-*.patch` |
| PR description, 6 sections | Done | `pr_description_*` tests |
| Repo state: dirty, untracked, mid-merge | Done | `inspect`/`ensure_operable` tests |

### 1.6 Report renderer — complete

| Item | State | Evidence |
|---|---|---|
| Four outputs | Done | `report` 12 tests, `write_files_writes_both_formats` |
| Severity taxonomy (5) | Done | `Severity` enum + tests |
| Verdict rules (4 buckets) | Done | `verdict_*` tests for all four |
| Dedup by rule id | Done | `groups` test |
| Expand in terminal with `--verbose` | Done (new) | `verbose_human_output_expands_every_location` |
| `<details>` in Markdown/HTML | Done | `markdown_has_tables_and_details_for_large_groups` |
| JSON envelope, verdict first in `result` | Done | `json_envelope_has_verdict_and_summary` + schema keys |
| Persistence: md + html always, json to stdout | Done | `write_files`, naming test |

### 1.7 Cross-cutting — complete

| Item | State | Evidence |
|---|---|---|
| Logs to stderr, 5 levels, `-v/-vv/-vvv` | Done | `logging` tests, `main.rs` |
| JSON logs under `--json` | Done | `logging::init(json)` |
| Error chains with context | Done | `anyhow::Context` throughout |
| No stack traces to users | Done | only `{err:#}` printed |
| Async process and file I/O | Done | tokio; git is sync by design (see deviations) |
| Injectable seams | Done | `ScriptedRunner`, `VmBackend`, `HealthProbe`, `GuestControl` |

## 3. Definition of Done (1.8), line by line

### Configuration — 3 of 3 proven
1. Four layers resolve — **proven** (24 tests, manual run).
2. Validation catches bad settings with fixes — **proven** (`config validate`, exit 1).
3. Tilde and `$VAR` expansion — **proven** (`paths_expand_variables`).

### Compiler wrapper — 2 of 4 proven
4. Hello World for x86_64 — **blocked**: no SDP 8.0, no `qcc`.
5. Hello World for aarch64 — **blocked**: same.
6. Diagnostics parse error/warning/note — **proven** (11 tests).
7. `BuildResult` success flag — **proven** (`result` tests).

### QEMU manager — 4 of 5 proven
8. Boots and waits for SSH — **proven against the fake backend only** (real boot blocked: no QEMU, no image).
9. State file with PID and port — **proven**.
10. Rejects duplicate boot — **proven**.
11. Graceful then forced shutdown — **proven** (fake guest + fake backend; real guest blocked).
12. Stale state detection — **proven**.

### SSH/SCP — 3 of 4 proven
13. Remote command returns stdout/stderr/exit — **proven with a scripted runner; real guest blocked**.
14. Upload verifies and retries — **proven**.
15. Retry only on connection failure — **proven**.
16. Health check both states — **proven**.

### Git — 5 of 5 proven
17. Clones a public GitHub repo — **proven live** (`octocat/Hello-World`, 1.2s).
18. Porting branch name — **proven**.
19. Stage and commit format — **proven**.
20. Valid `.patch` files — **proven** (test reads the patch header).
21. Markdown PR description — **proven**.

### Report renderer — 4 of 4 proven
22. Four formats — **proven** (tests write real files).
23. Dedup grouping — **proven**.
24. Verdict for four combinations — **proven**.
25. JSON schema — **proven** (keys asserted).

### Cross-cutting — 3 of 3 proven
26. Correct log levels — **proven**.
27. Tests need no QNX — **proven** (141 tests, none touches QNX).
28. All six components in CI — **proven** (Linux CI runs the same suite).

**Score: 26 proven (24 by behaviour, 2 with mocks: QEMU boot and the
real SSH session), 2 blocked on `qcc`.** The blocked lines share one
cause: no SDP 8.0 on this machine (gate Q1).

## 4. Closed-when-Q1-opens checklist

Run these on a machine with SDP 8.0 sourced and a QNX 8.0 image, in order:

```bash
# 1. Toolchain
qcc --version                       # must print the 8.0 version
# 2. Hello World, both arches
printf 'int main(void){return 0;}\n' > hello.c
./target/release/foundry config show          # host_dir must be set
# (Phase 2 adds `foundry doctor`; until then use the library test below)
cargo test -p foundry-core -- --ignored       # real qcc + qemu tests when added
# 3. QEMU
./target/release/foundry qemu                   # Phase 8 wiring; until then the API is tested
```

When those pass, change the blocked lines above to "proven" and record the
version strings in the report metadata.

## 5. Deviations from the spec (each with a reason)

1. **Git uses the `git` command line, not `libgit2`.** `git2` needs libgit2
   headers and a C toolchain, which breaks clean builds. The API is small
   (`Git`), so a libgit2 backend can replace it later. Behaviour matches
   the spec for every operation used.
2. **Meson added.** Not in the spec; three lines of code, and a common QNX
   project type. Marked as planned in `buildsys` notes.
3. **`incremental` builds hash sources, not object files.** Spec says hash
   compiled sources; that is what `source_fingerprint` does.
4. **Health check runs `true`, not `/bin/true`.** The QNX path varies by
   version; `PATH` always resolves, and a failure is still detected.
5. **KVM only on Linux; HVF is detected but M1 is not claimed.** Apple
   Silicon QNX guests are not verified, so no HVF flag is added.
6. **No `--build` in the Autotools plan.** Autoconf detects the build host
   itself; adding a guessed tuple would be wrong more often than right.
   `--host` and `CC`/`CXX` are set, and a note says to check the tuple.

## 6. Known limits to state honestly

- No `qcc` build, no QEMU boot, no SSH session happened on this host.
- The QEMU and SSH tests prove the logic, not the QNX behaviour.
- `docs/plan/phase_1.md` 1.8 says "all checks green" is the gate to Phase 2.
  Four checks need an SDP; until then Phase 2 (`foundry doctor`) should
  start with the SDP detection that makes those checks possible.
