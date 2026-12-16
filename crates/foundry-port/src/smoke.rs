//! Stage 11 — smoke testing (§5.13).
//!
//! Tries the four spec strategies in order (help flag, version
//! flag, timeout run, process existence), stopping at the first
//! pass. The guest transport sits behind [`SmokeRunner`]: a real
//! SSH impl in production, a scripted fake in tests. Bounded runs
//! rely on the guest's `timeout` command — its availability on
//! QNX 8.0 is NOT VERIFIED–QEMU (the command strings are built so
//! a missing `timeout` degrades to Inconclusive, never a crash
//! verdict).

use std::sync::Arc;

use foundry_core::config::Config;
use foundry_core::proc::{ProcessOutput, SystemRunner};
use foundry_core::ssh::SshExecutor;
use serde::{Deserialize, Serialize};

/// Which strategy produced the verdict (§5.13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmokeStrategy {
    /// `--help` / `-h`.
    HelpFlag,
    /// `--version` / `-V`.
    VersionFlag,
    /// No-argument run killed after a timeout.
    TimeoutRun,
    /// Daemon-style: still alive after 2 seconds.
    ProcessExistence,
}

impl SmokeStrategy {
    /// Human-readable label for reports.
    pub fn label(self) -> &'static str {
        match self {
            SmokeStrategy::HelpFlag => "help flag",
            SmokeStrategy::VersionFlag => "version flag",
            SmokeStrategy::TimeoutRun => "timeout run",
            SmokeStrategy::ProcessExistence => "process existence",
        }
    }
}

/// Final smoke verdict (§5.13.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmokeVerdict {
    /// Binary loaded, ran, and behaved (§5.13.3 PASS criteria).
    Passed,
    /// Binary died from a signal.
    FailedCrash,
    /// A shared library was not found (name carried).
    FailedLibrary(String),
    /// Ran without crashing but produced no confirming evidence.
    Inconclusive,
    /// Smoke test did not run (reason carried).
    Skipped(String),
}

impl SmokeVerdict {
    /// Spec label for reports.
    pub fn label(&self) -> String {
        match self {
            SmokeVerdict::Passed => "PASSED".into(),
            SmokeVerdict::FailedCrash => "FAILED (crash)".into(),
            SmokeVerdict::FailedLibrary(lib) => format!("FAILED (library not found: {lib})"),
            SmokeVerdict::Inconclusive => "INCONCLUSIVE".into(),
            SmokeVerdict::Skipped(_) => "SKIPPED".into(),
        }
    }

    fn severity_rank(&self) -> u8 {
        match self {
            SmokeVerdict::FailedLibrary(_) => 3,
            SmokeVerdict::FailedCrash => 2,
            SmokeVerdict::Inconclusive => 1,
            _ => 0,
        }
    }
}

/// Recorded smoke outcome for the report (§5.13.4, §5.14.1 §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmokeResult {
    /// Remote binary path that was exercised.
    pub binary: String,
    /// Strategy that decided the verdict, when one ran.
    pub strategy: Option<SmokeStrategy>,
    /// Final verdict.
    pub verdict: SmokeVerdict,
    /// Human-readable explanation.
    pub detail: String,
    /// Tail of the deciding attempt's combined output.
    pub output_tail: String,
}

impl SmokeResult {
    /// Builds a Skipped result (smoke not run, with the reason).
    pub fn skipped(binary: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            strategy: None,
            verdict: SmokeVerdict::Skipped(reason.into()),
            detail: String::new(),
            output_tail: String::new(),
        }
    }
}

/// Guest execution seam for smoke runs.
#[async_trait::async_trait]
pub trait SmokeRunner: Send + Sync {
    /// Runs `command` on the guest; `timeout_secs` > 0 bounds the
    /// run (guest-side `timeout` in the SSH impl).
    async fn run(
        &self,
        command: &str,
        timeout_secs: u32,
    ) -> Result<ProcessOutput, String>;
}

/// Production smoke runner over core SSH/SCP.
pub struct SshSmokeRunner {
    executor: SshExecutor,
}

impl SshSmokeRunner {
    /// Binds to the guest on `ssh_port`.
    pub fn new(config: &Config, ssh_port: u16) -> std::result::Result<Self, String> {
        let executor =
            SshExecutor::new(config, ssh_port, Arc::new(SystemRunner)).map_err(|e| format!("{e:#}"))?;
        Ok(Self { executor })
    }
}

#[async_trait::async_trait]
impl SmokeRunner for SshSmokeRunner {
    async fn run(&self, command: &str, timeout_secs: u32) -> Result<ProcessOutput, String> {
        let guest_command = if timeout_secs > 0 {
            format!("timeout -s KILL {timeout_secs}s {command}")
        } else {
            command.to_string()
        };
        let result = self
            .executor
            .run(&guest_command)
            .await
            .map_err(|e| format!("{e:#}"))?;
        Ok(ProcessOutput {
            exit_code: result.exit_code,
            stdout: result.stdout,
            stderr: result.stderr,
            duration_ms: result.duration_ms,
            timed_out: false,
        })
    }
}

/// Extracts a missing-shared-library name, if the output shows one.
fn extract_missing_library(combined: &str) -> Option<String> {
    let lower = combined.to_ascii_lowercase();
    let looks_missing = lower.contains("no such file or directory")
        || lower.contains("library not found")
        || lower.contains("cannot open shared")
        || lower.contains("can't load library")
        || lower.contains("cannot load library");
    if !looks_missing {
        return None;
    }
    // First `.so`-suffixed token in the output.
    for token in combined.split(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '\'' | '"' | '(' | ')' | ',' | ';')
    }) {
        if token.contains(".so") {
            let name = token
                .rsplit('/')
                .next()
                .unwrap_or(token)
                .trim_end_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '-' && c != '_');
            if name.contains(".so") {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn signalled(exit: Option<i32>) -> bool {
    matches!(exit, Some(code) if code > 128)
}

/// Classifies one attempt (§5.13.3). Pure: the table tests drive it.
pub fn classify(strategy: SmokeStrategy, out: &ProcessOutput, timeout_secs: u32) -> SmokeVerdict {
    let combined = format!("{}{}", out.stdout, out.stderr);
    let has_output = !combined.trim().is_empty();
    if let Some(lib) = extract_missing_library(&combined) {
        return SmokeVerdict::FailedLibrary(lib);
    }
    match strategy {
        SmokeStrategy::HelpFlag | SmokeStrategy::VersionFlag => {
            if matches!(out.exit_code, Some(0) | Some(1)) && (has_output || out.duration_ms >= 2000)
            {
                SmokeVerdict::Passed
            } else if signalled(out.exit_code) {
                SmokeVerdict::FailedCrash
            } else {
                SmokeVerdict::Inconclusive
            }
        }
        SmokeStrategy::TimeoutRun => {
            let killed = out.timed_out
                || matches!(out.exit_code, Some(124) | Some(137))
                || (timeout_secs > 0
                    && out.duration_ms >= u64::from(timeout_secs) * 1000 - 250);
            if killed {
                if out.duration_ms >= 2000 {
                    SmokeVerdict::Passed
                } else {
                    SmokeVerdict::Inconclusive
                }
            } else if matches!(out.exit_code, Some(0) | Some(1)) {
                if has_output || out.duration_ms >= 2000 {
                    SmokeVerdict::Passed
                } else {
                    SmokeVerdict::Inconclusive
                }
            } else if signalled(out.exit_code) {
                SmokeVerdict::FailedCrash
            } else {
                SmokeVerdict::Inconclusive
            }
        }
        SmokeStrategy::ProcessExistence => {
            if out.stdout.contains("FOUNDRY_ALIVE") {
                SmokeVerdict::Passed
            } else if let Some(code) = parse_gone_code(&out.stdout) {
                if code > 128 {
                    SmokeVerdict::FailedCrash
                } else {
                    SmokeVerdict::Inconclusive
                }
            } else {
                SmokeVerdict::Inconclusive
            }
        }
    }
}

fn parse_gone_code(stdout: &str) -> Option<i32> {
    let marker = "FOUNDRY_GONE:";
    let pos = stdout.find(marker)?;
    let rest = &stdout[pos + marker.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
    digits.parse().ok()
}

fn tail(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    text.chars().skip(text.chars().count() - max_chars).collect()
}

/// Runs the strategy ladder (§5.13.2) against `binary` (remote path).
pub async fn run_smoke_tests(runner: &dyn SmokeRunner, binary: &str) -> SmokeResult {
    let attempts: [(SmokeStrategy, String, u32); 6] = [
        (SmokeStrategy::HelpFlag, format!("{binary} --help"), 5),
        (SmokeStrategy::HelpFlag, format!("{binary} -h"), 5),
        (SmokeStrategy::VersionFlag, format!("{binary} --version"), 5),
        (SmokeStrategy::VersionFlag, format!("{binary} -V"), 5),
        (SmokeStrategy::TimeoutRun, binary.to_string(), 3),
        (
            SmokeStrategy::ProcessExistence,
            format!(
                "{binary} >/dev/null 2>&1 & pid=$!; sleep 2; \
                 if kill -0 $pid 2>/dev/null; then echo FOUNDRY_ALIVE; \
                 kill $pid 2>/dev/null; \
                 else wait $pid 2>/dev/null; echo FOUNDRY_GONE:$?; fi"
            ),
            0,
        ),
    ];
    let mut worst: Option<(SmokeVerdict, SmokeStrategy, String)> = None;
    for (strategy, command, timeout_secs) in &attempts {
        let (verdict, output) = match runner.run(command, *timeout_secs).await {
            Ok(out) => {
                let combined = format!("{}{}", out.stdout, out.stderr);
                (classify(*strategy, &out, *timeout_secs), combined)
            }
            Err(err) => (SmokeVerdict::Inconclusive, err),
        };
        if verdict == SmokeVerdict::Passed {
            return SmokeResult {
                binary: binary.to_string(),
                strategy: Some(*strategy),
                verdict,
                detail: format!("passed via {} ({command})", strategy.label()),
                output_tail: tail(&output, 2000),
            };
        }
        let replaces = match &worst {
            None => true,
            Some((current, _, _)) => verdict.severity_rank() > current.severity_rank(),
        };
        if replaces {
            worst = Some((verdict, *strategy, output));
        }
    }
    let (verdict, strategy, output) = worst.expect("attempts are non-empty");
    let detail = match &verdict {
        SmokeVerdict::FailedLibrary(lib) => {
            format!("shared library '{lib}' not found on the guest; it was not deployed or is not a QNX system library")
        }
        SmokeVerdict::FailedCrash => {
            format!("binary crashed (signal) under the {} strategy", strategy.label())
        }
        _ => format!(
            "no strategy confirmed a clean run (last decisive attempt: {})",
            strategy.label()
        ),
    };
    SmokeResult {
        binary: binary.to_string(),
        strategy: Some(strategy),
        verdict,
        detail,
        output_tail: tail(&output, 2000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn out(exit: Option<i32>, stdout: &str, stderr: &str, duration_ms: u64) -> ProcessOutput {
        ProcessOutput {
            exit_code: exit,
            stdout: stdout.into(),
            stderr: stderr.into(),
            duration_ms,
            timed_out: false,
        }
    }

    #[test]
    fn classify_help_and_version() {
        assert_eq!(
            classify(SmokeStrategy::HelpFlag, &out(Some(0), "Usage: x\n", "", 300), 5),
            SmokeVerdict::Passed
        );
        assert_eq!(
            classify(SmokeStrategy::VersionFlag, &out(Some(1), "x 1.0\n", "", 100), 5),
            SmokeVerdict::Passed
        );
        // Silent quick exit proves nothing yet.
        assert_eq!(
            classify(SmokeStrategy::HelpFlag, &out(Some(0), "", "", 50), 5),
            SmokeVerdict::Inconclusive
        );
        // Usage error exit 2 → try next strategy, not a crash.
        assert_eq!(
            classify(SmokeStrategy::HelpFlag, &out(Some(2), "bad flag\n", "", 100), 5),
            SmokeVerdict::Inconclusive
        );
        assert_eq!(
            classify(SmokeStrategy::HelpFlag, &out(Some(139), "", "Segmentation fault\n", 80), 5),
            SmokeVerdict::FailedCrash
        );
    }

    #[test]
    fn classify_timeout_run() {
        // Killed by guest timeout after the full window → ran 3s.
        assert_eq!(
            classify(SmokeStrategy::TimeoutRun, &out(Some(137), "", "", 3000), 3),
            SmokeVerdict::Passed
        );
        assert_eq!(
            classify(SmokeStrategy::TimeoutRun, &out(Some(124), "starting\n", "", 3010), 3),
            SmokeVerdict::Passed
        );
        // Clean quick exit with output.
        assert_eq!(
            classify(SmokeStrategy::TimeoutRun, &out(Some(0), "done\n", "", 400), 3),
            SmokeVerdict::Passed
        );
        // Signal death well before the timeout.
        assert_eq!(
            classify(SmokeStrategy::TimeoutRun, &out(Some(139), "", "", 300), 3),
            SmokeVerdict::FailedCrash
        );
    }

    #[test]
    fn classify_library_not_found_extracts_name() {
        let verdict = classify(
            SmokeStrategy::HelpFlag,
            &out(
                Some(127),
                "",
                "/tmp/bin/demo: error while loading shared libraries: libfoo.so.1: cannot open shared object file: No such file or directory\n",
                120,
            ),
            5,
        );
        assert_eq!(verdict, SmokeVerdict::FailedLibrary("libfoo.so.1".into()));
    }

    #[test]
    fn classify_process_existence() {
        assert_eq!(
            classify(
                SmokeStrategy::ProcessExistence,
                &out(Some(0), "FOUNDRY_ALIVE\n", "", 2100),
                0
            ),
            SmokeVerdict::Passed
        );
        assert_eq!(
            classify(
                SmokeStrategy::ProcessExistence,
                &out(Some(0), "FOUNDRY_GONE:139\n", "", 2100),
                0
            ),
            SmokeVerdict::FailedCrash
        );
        assert_eq!(
            classify(
                SmokeStrategy::ProcessExistence,
                &out(Some(0), "FOUNDRY_GONE:0\n", "", 2100),
                0
            ),
            SmokeVerdict::Inconclusive
        );
    }

    /// Scripted fake: answers in order, records commands.
    struct FakeRunner {
        outputs: Mutex<Vec<Result<ProcessOutput, String>>>,
        commands: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl SmokeRunner for FakeRunner {
        async fn run(&self, command: &str, _timeout_secs: u32) -> Result<ProcessOutput, String> {
            self.commands.lock().unwrap().push(command.to_string());
            let mut guard = self.outputs.lock().unwrap();
            if guard.is_empty() {
                return Err("script exhausted".into());
            }
            guard.remove(0)
        }
    }

    #[tokio::test]
    async fn falls_through_strategies_to_first_pass() {
        let fake = FakeRunner {
            outputs: Mutex::new(vec![
                Ok(out(Some(2), "", "", 90)),                    // --help: usage error
                Ok(out(Some(0), "", "", 60)),                    // -h: silent
                Ok(out(Some(0), "demo 1.2.3\n", "", 110)),       // --version: pass
            ]),
            commands: Mutex::new(Vec::new()),
        };
        let result = run_smoke_tests(&fake, "/tmp/foundry-port/demo/demo").await;
        assert_eq!(result.verdict, SmokeVerdict::Passed);
        assert_eq!(result.strategy, Some(SmokeStrategy::VersionFlag));
        assert_eq!(fake.commands.lock().unwrap().len(), 3);
        assert!(result.output_tail.contains("demo 1.2.3"));
    }

    #[tokio::test]
    async fn library_failure_wins_over_inconclusive() {
        let fake = FakeRunner {
            outputs: Mutex::new(vec![
                Ok(out(
                    Some(127),
                    "",
                    "libbar.so: cannot open shared object file: No such file or directory\n",
                    100,
                )),
                Ok(out(Some(2), "", "", 50)),
                Ok(out(Some(2), "", "", 50)),
                Ok(out(Some(2), "", "", 50)),
                Ok(out(Some(2), "", "", 50)),
                Ok(out(Some(0), "FOUNDRY_GONE:0\n", "", 2000)),
            ]),
            commands: Mutex::new(Vec::new()),
        };
        let result = run_smoke_tests(&fake, "/tmp/demo").await;
        assert_eq!(result.verdict, SmokeVerdict::FailedLibrary("libbar.so".into()));
        assert!(result.detail.contains("libbar.so"), "{}", result.detail);
    }
}
