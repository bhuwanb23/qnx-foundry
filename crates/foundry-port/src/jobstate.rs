//! Dashboard state producers (Phase 10, spec 10.6/10.7).
//!
//! `foundry port` writes two JSON artifacts the dashboard's
//! Panels 3/4 watch:
//!
//! * `<state>/jobs/<job-id>.json` — one file per port run, updated
//!   atomically (temp + rename) at stage changes and after every
//!   auto-fix iteration, schema per §10.6.
//! * `<state>/builds/<timestamp>-<name>.json` — one file per build
//!   (initial + each rebuild), written `IN_PROGRESS` at build
//!   start and overwritten with the final verdict (§10.7).
//!
//! Both writers are **best-effort**: a failure to write never
//! fails the port run (the pipeline notes a warning only). Job
//! ids are UUID-shaped strings derived from timestamp+pid+counter
//! (no `uuid` crate, per the Phase 10 dependency decision).

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde::Serialize;

use crate::diagnostics::{DiagSeverity, PortDiagnostic};
use crate::pipeline::Stage;
use crate::smoke::SmokeVerdict;

static JOB_COUNTER: AtomicU64 = AtomicU64::new(0);
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn utc_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// FNV-1a hash, used only to shape job ids like UUIDs.
fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// UUID-shaped job id (`xxxxxxxx-xxxx-4xxx-xxxx-xxxxxxxxxxxx`)
/// derived from UTC timestamp + pid + per-process counter.
pub fn new_job_id() -> String {
    let counter = JOB_COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = format!(
        "{}:{}:{}",
        chrono::Utc::now().format("%Y%m%dT%H%M%S%.3f"),
        std::process::id(),
        counter
    );
    let h1 = fnv1a(seed.as_bytes());
    let h2 = fnv1a(format!("{seed}:2").as_bytes());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        (h1 >> 32) as u32,
        (h1 >> 16) as u16,
        (h1 & 0x0fff) as u16,
        0x8000 | ((h2 >> 48) as u16 & 0x3fff),
        h2 & 0xffff_ffff_ffff
    )
}

/// Writes `value` as JSON to `dir/filename` atomically
/// (temp file in the same directory + rename). The dashboard
/// watchers skip filenames containing `.tmp`.
fn atomic_write_json<T: Serialize>(dir: &Path, filename: &str, value: &T) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(value)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("{filename}.tmp-{}-{counter}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, dir.join(filename))?;
    Ok(())
}

/// Last `n` non-empty lines of build output (schema `build_log_tail`).
fn tail_lines(output: &str, n: usize) -> Vec<String> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(n)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// Rule id -> display name ("R5: epoll compatibility"), for the
/// schema's `rules_applied: Vec<String>` entries.
fn rule_display_names() -> HashMap<u32, String> {
    crate::rules::all_rules()
        .into_iter()
        .map(|rule| (u32::from(rule.id), format!("R{}: {}", rule.id, rule.name)))
        .collect()
}

/// Maps a smoke verdict to the §10.6 `smoke_test_verdict` string
/// (`PASS`/`FAIL`; skipped runs stay `null`).
pub fn smoke_verdict_str(verdict: &SmokeVerdict) -> Option<&'static str> {
    match verdict {
        SmokeVerdict::Passed => Some("PASS"),
        SmokeVerdict::FailedCrash | SmokeVerdict::FailedLibrary(_) | SmokeVerdict::Inconclusive => {
            Some("FAIL")
        }
        SmokeVerdict::Skipped(_) => None,
    }
}

/// §10.6 job state file (serialized form).
#[derive(Debug, Clone, Serialize)]
pub struct PortJobState {
    pub job_id: String,
    pub status: String,
    pub repo_url: String,
    pub repo_name: String,
    pub start_time_utc: String,
    pub last_update_utc: String,
    pub current_stage: u8,
    pub current_stage_name: String,
    pub iteration_count: u32,
    pub max_iterations: u32,
    pub total_errors_at_start: u32,
    pub current_error_count: u32,
    pub errors_fixed: u32,
    pub files_patched: u32,
    pub rules_applied: Vec<String>,
    pub last_error_summary: String,
    pub smoke_test_verdict: Option<String>,
    pub elapsed_seconds: u64,
    pub build_log_tail: Vec<String>,
}

/// Best-effort writer for one port job's §10.6 state file.
pub struct JobStateWriter {
    dir: PathBuf,
    job: PortJobState,
    started: Instant,
    rule_names: HashMap<u32, String>,
    seen_rules: Vec<u32>,
}

impl JobStateWriter {
    /// Creates the writer for a new run (status `RUNNING`,
    /// stage 1). Call [`Self::write`] for the first emission.
    pub fn new(dir: PathBuf, repo_url: &str, repo_name: &str, max_iterations: u32) -> Self {
        let now = utc_now();
        Self {
            dir,
            started: Instant::now(),
            rule_names: rule_display_names(),
            seen_rules: Vec::new(),
            job: PortJobState {
                job_id: new_job_id(),
                status: "RUNNING".to_string(),
                repo_url: repo_url.to_string(),
                repo_name: repo_name.to_string(),
                start_time_utc: now.clone(),
                last_update_utc: now,
                current_stage: 1,
                current_stage_name: Stage::InputValidation.label().to_string(),
                iteration_count: 0,
                max_iterations,
                total_errors_at_start: 0,
                current_error_count: 0,
                errors_fixed: 0,
                files_patched: 0,
                rules_applied: Vec::new(),
                last_error_summary: String::new(),
                smoke_test_verdict: None,
                elapsed_seconds: 0,
                build_log_tail: Vec::new(),
            },
        }
    }

    /// Job id of this run (what `--port-job` pins to).
    pub fn job_id(&self) -> &str {
        &self.job.job_id
    }

    fn stamp(&mut self) {
        self.job.last_update_utc = utc_now();
        self.job.elapsed_seconds = self.started.elapsed().as_secs();
    }

    /// Records the newly-entered pipeline stage.
    pub fn set_stage(&mut self, stage: Stage) {
        self.job.current_stage = stage.number();
        self.job.current_stage_name = stage.label().to_string();
        self.stamp();
    }

    /// Records one completed auto-fix iteration (Stage 8 data:
    /// pre-rebuild error count for this iteration, cumulative
    /// distinct files patched, rules matched this iteration,
    /// first error's message, tail of the build output that
    /// produced the diagnostics).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_iteration(
        &mut self,
        iteration: u32,
        current_errors: u32,
        files_patched: u32,
        matched_rule_ids: &[u32],
        last_error: &str,
        build_output: &str,
    ) {
        if self.job.total_errors_at_start == 0 && current_errors > 0 {
            self.job.total_errors_at_start = current_errors;
        }
        self.job.iteration_count = iteration;
        self.job.current_error_count = current_errors;
        self.job.errors_fixed = self
            .job
            .total_errors_at_start
            .saturating_sub(current_errors);
        self.job.files_patched = files_patched;
        for id in matched_rule_ids {
            if !self.seen_rules.contains(id) {
                self.seen_rules.push(*id);
                let display = self
                    .rule_names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("R{id}"));
                self.job.rules_applied.push(display);
            }
        }
        if !last_error.is_empty() {
            self.job.last_error_summary = last_error.to_string();
        }
        self.job.build_log_tail = tail_lines(build_output, 5);
        self.stamp();
    }

    /// Updates the remaining-error count after a rebuild
    /// recount (Stage 9 Progress/Success arms).
    pub fn set_current_errors(&mut self, current_errors: u32) {
        if self.job.total_errors_at_start == 0 && current_errors > 0 {
            self.job.total_errors_at_start = current_errors;
        }
        self.job.current_error_count = current_errors;
        self.job.errors_fixed = self
            .job
            .total_errors_at_start
            .saturating_sub(current_errors);
        self.stamp();
    }

    /// Final emission: `COMPLETE`/`FAILED` (+ smoke verdict).
    pub fn finish(&mut self, status: &str, smoke: Option<&str>) {
        self.job.status = status.to_string();
        self.job.smoke_test_verdict = smoke.map(str::to_string);
        self.stamp();
    }

    /// Atomically writes the current snapshot. Errors are
    /// returned for the caller to warn about (best-effort).
    pub fn write(&self) -> io::Result<()> {
        atomic_write_json(&self.dir, &format!("{}.json", self.job.job_id), &self.job)
    }
}

/// §10.7 build result file (serialized form).
#[derive(Debug, Clone, Serialize)]
pub struct BuildResultState {
    pub name: String,
    pub verdict: String,
    pub start_time_utc: String,
    pub duration_ms: u64,
    pub error_count: u32,
    pub warning_count: u32,
    pub files_compiled: u32,
    pub trigger: String,
    pub error_summary: Vec<String>,
}

/// One in-flight build's output handle: file path + start instant.
pub struct BuildRun {
    path: PathBuf,
    started: Instant,
    start_time_utc: String,
}

impl BuildRun {
    /// Build start Instant (for duration measurement).
    pub fn started(&self) -> Instant {
        self.started
    }

    /// Path of the result file (provisional + final).
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn build_filename(repo_name: &str, stamp: &str) -> String {
    // `<timestamp>-<name>.json` with millisecond resolution so
    // back-to-back builds (initial + rebuild within one second)
    // never collide on the same provisional/final record.
    format!("{stamp}-{repo_name}.json")
}

/// Begins a build record: writes the provisional `IN_PROGRESS`
/// file (best-effort) and returns its handle.
pub fn build_begin(builds_dir: &Path, repo_name: &str) -> BuildRun {
    let started = Instant::now();
    let start_time_utc = utc_now();
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.3f").to_string();
    let filename = build_filename(repo_name, &stamp);
    let result = BuildResultState {
        name: repo_name.to_string(),
        verdict: "IN_PROGRESS".to_string(),
        start_time_utc: start_time_utc.clone(),
        duration_ms: 0,
        error_count: 0,
        warning_count: 0,
        files_compiled: 0,
        trigger: "foundry port".to_string(),
        error_summary: Vec::new(),
    };
    let _ = atomic_write_json(builds_dir, &filename, &result);
    BuildRun {
        path: builds_dir.join(filename),
        started,
        start_time_utc,
    }
}

/// Finishes a build record: overwrites the provisional file with
/// the final verdict, counts, and top-3 error summaries
/// (best-effort; returns the write result for warning).
pub fn build_finish(
    run: &BuildRun,
    dir: &Path,
    repo_name: &str,
    success: bool,
    diagnostics: &[PortDiagnostic],
) -> io::Result<()> {
    let error_count = diagnostics
        .iter()
        .filter(|d| d.severity.is_error())
        .count() as u32;
    let warning_count = diagnostics
        .iter()
        .filter(|d| d.severity == DiagSeverity::Warning)
        .count() as u32;
    let error_summary = diagnostics
        .iter()
        .filter(|d| d.severity.is_error())
        .take(3)
        .map(|d| {
            let line = format!("{}:{}: {}", d.file, d.line, d.message);
            line.chars().take(160).collect::<String>()
        })
        .collect();
    let filename = run
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| build_filename(repo_name, &run.start_time_utc));
    let result = BuildResultState {
        name: repo_name.to_string(),
        verdict: if success { "PASS" } else { "FAIL" }.to_string(),
        start_time_utc: run.start_time_utc.clone(),
        duration_ms: run.started.elapsed().as_millis() as u64,
        error_count,
        warning_count,
        files_compiled: 0,
        trigger: "foundry port".to_string(),
        error_summary,
    };
    atomic_write_json(dir, &filename, &result)
}

/// Distinct files modified across all recorded iterations
/// (schema `files_patched` is cumulative).
pub fn distinct_files_patched(iterations: &[crate::state::IterationRecord]) -> u32 {
    let mut seen: Vec<&str> = Vec::new();
    for record in iterations {
        for file in &record.files_modified {
            if !seen.contains(&file.as_str()) {
                seen.push(file);
            }
        }
    }
    seen.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::parse_diagnostics;
    use std::path::PathBuf as StdPathBuf;

    #[test]
    fn job_id_is_uuid_shaped_and_unique() {
        let a = new_job_id();
        let b = new_job_id();
        assert_ne!(a, b);
        let parts: Vec<&str> = a.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[2].len(), 4);
        assert!(parts[2].starts_with('4'), "{a}");
        assert_eq!(parts[4].len(), 12);
    }

    #[test]
    fn job_writer_round_trips_schema() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer =
            JobStateWriter::new(dir.path().to_path_buf(), "https://github.com/gabime/spdlog", "spdlog", 15);
        writer.set_stage(Stage::Rebuild);
        writer.apply_iteration(
            6,
            23,
            4,
            &[5],
            "'EPOLLIN' was not declared in this scope",
            "line1\nline2\nline3\nline4\nline5\nline6\nline7\n",
        );
        writer.write().unwrap();
        let file = dir.path().join(format!("{}.json", writer.job_id()));
        let text = std::fs::read_to_string(&file).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["status"], "RUNNING");
        assert_eq!(value["repo_name"], "spdlog");
        assert_eq!(value["current_stage"], 9);
        assert_eq!(value["current_stage_name"], "Rebuilding");
        assert_eq!(value["iteration_count"], 6);
        assert_eq!(value["max_iterations"], 15);
        // First iteration baselines total at the pre-fix count.
        assert_eq!(value["total_errors_at_start"], 23);
        assert_eq!(value["current_error_count"], 23);
        assert_eq!(value["errors_fixed"], 0);
        assert_eq!(value["files_patched"], 4);
        let rules = value["rules_applied"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        assert!(rules[0].as_str().unwrap().starts_with("R5"), "{rules:?}");
        assert_eq!(value["build_log_tail"].as_array().unwrap().len(), 5);
        // No leftover temp files.
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect();
        assert_eq!(names, vec![format!("{}.json", writer.job_id())], "{names:?}");

        // Post-rebuild recount + finish.
        writer.set_current_errors(0);
        writer.finish("COMPLETE", Some("PASS"));
        writer.write().unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(value["status"], "COMPLETE");
        assert_eq!(value["errors_fixed"], 23);
        assert_eq!(value["smoke_test_verdict"], "PASS");
    }

    #[test]
    fn build_begin_and_finish_write_provisional_then_final() {
        let dir = tempfile::tempdir().unwrap();
        let run = build_begin(dir.path(), "spdlog");
        let provisional: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(run.path()).unwrap()).unwrap();
        assert_eq!(provisional["verdict"], "IN_PROGRESS");
        assert_eq!(provisional["name"], "spdlog");

        let output = "src/main.c:1:10: fatal error: sys/epoll.h: No such file or directory\n\
                      src/main.c:5:9: error: 'EPOLLIN' was not declared in this scope\n\
                      src/main.c:9:2: warning: unused variable 'x' [-Wunused-variable]\n";
        let diags = parse_diagnostics(output, Path::new("."));
        build_finish(&run, dir.path(), "spdlog", false, &diags).unwrap();
        let final_value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(run.path()).unwrap()).unwrap();
        assert_eq!(final_value["verdict"], "FAIL");
        assert_eq!(final_value["error_count"], 2);
        assert_eq!(final_value["warning_count"], 1);
        let summary = final_value["error_summary"].as_array().unwrap();
        assert_eq!(summary.len(), 2);
        assert!(summary[0].as_str().unwrap().contains("epoll.h"), "{summary:?}");
        assert!(final_value["duration_ms"].as_u64().unwrap() < 60_000);
        // Still exactly one file (provisional overwritten in place).
        let count = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(count, 1);
    }

    #[test]
    fn smoke_mapping() {
        assert_eq!(smoke_verdict_str(&SmokeVerdict::Passed), Some("PASS"));
        assert_eq!(smoke_verdict_str(&SmokeVerdict::FailedCrash), Some("FAIL"));
        assert_eq!(
            smoke_verdict_str(&SmokeVerdict::FailedLibrary("libx.so".into())),
            Some("FAIL")
        );
        assert_eq!(smoke_verdict_str(&SmokeVerdict::Skipped("n/a".into())), None);
    }

    #[test]
    fn tail_lines_takes_last_five_nonblank() {
        let tail = tail_lines("a\n\nb\nc\nd\ne\nf\ng\n", 5);
        assert_eq!(tail, vec!["c", "d", "e", "f", "g"]);
    }

    #[test]
    fn writer_into_missing_dirs_creates_them() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join(StdPathBuf::from("a/b/jobs"));
        let writer = JobStateWriter::new(deep.clone(), "u", "r", 1);
        writer.write().unwrap();
        assert!(deep.join(format!("{}.json", writer.job_id())).is_file());
    }
}
