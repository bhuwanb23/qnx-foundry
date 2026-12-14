//! QNX compiler (`qcc`) wrapper.
//!
//! `qcc` is a driver: it picks the GCC cross-compiler for the target and
//! adds QNX flags. This module centralises how to invoke it so no feature
//! builds its own command line.
//!
//! Nothing here claims a QNX build happened. Callers pass a [`Runner`];
//! only a real `qcc` plus a QNX sysroot produce a real [`BuildResult`].

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::config::{Arch, Config};
use crate::diagnostics::{self, Diagnostic};
use crate::proc::{CommandSpec, LineSink, ProcessOutput, Runner};

/// Libraries that exist inside QNX libc and must not be linked explicitly.
pub const REDUNDANT_LIBS: [&str; 4] = ["-lpthread", "-lrt", "-ldl", "-lutil"];

/// A located `qcc` and the architecture it targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    /// Path to the `qcc` binary.
    pub qcc: PathBuf,
    /// Target architecture.
    pub arch: Arch,
}

impl Toolchain {
    /// Locates `qcc` from a resolved config.
    ///
    /// Looks in `qnx.host_dir/usr/bin/qcc` first, then on `PATH`.
    pub fn from_config(config: &Config) -> Result<Self> {
        if let Some(host) = &config.qnx.host_dir {
            if !host.is_dir() {
                bail!(
                    "qnx.host_dir is not a directory: {}; source the SDP environment script \
                     or fix the setting",
                    host.display()
                );
            }
            let qcc = host.join("usr").join("bin").join("qcc");
            if !qcc.is_file() {
                bail!(
                    "qcc is missing from {} (expected {}); check that this is a QNX SDP 8.0 \
                     host tree",
                    host.display(),
                    qcc.display()
                );
            }
            if let Some(target) = &config.qnx.target_dir {
                if !target.is_dir() {
                    bail!(
                        "qnx.target_dir is not a directory: {}; check the setting or unset it",
                        target.display()
                    );
                }
            }
            return Ok(Self {
                qcc,
                arch: config.qnx.arch,
            });
        }

        let Some(qcc) = crate::paths::find_in_path("qcc") else {
            bail!(
                "qcc not found. Source the QNX SDP 8.0 environment script (it sets QNX_HOST), \
                 or set qnx.host_dir in the config. See docs/dev-environment.md."
            );
        };
        Ok(Self {
            qcc,
            arch: config.qnx.arch,
        })
    }

    /// Builds a toolchain from explicit values (used by tests).
    pub fn new(qcc: impl Into<PathBuf>, arch: Arch) -> Self {
        Self {
            qcc: qcc.into(),
            arch,
        }
    }

    /// The `-V` target flag for `qcc`.
    pub fn target_flag(&self) -> &'static str {
        match self.arch {
            Arch::X86_64 => "-Vgcc_ntox86_64",
            Arch::Aarch64 => "-Vgcc_ntoaarch64le",
        }
    }

    /// QNX tool prefix used for `strip`, `ar`, and similar helpers.
    pub fn target_prefix(&self) -> &'static str {
        match self.arch {
            Arch::X86_64 => "ntox86_64",
            Arch::Aarch64 => "ntoaarch64le",
        }
    }

    /// Name of the matching `strip` tool.
    pub fn strip_tool(&self) -> String {
        format!("{}-strip", self.target_prefix())
    }

    /// Autotools `--host` value for this architecture.
    ///
    /// Kept in one place: check it against `qcc -V` output on your SDP and
    /// adjust here if your install reports a different tuple.
    pub fn autotools_host(&self) -> &'static str {
        match self.arch {
            Arch::X86_64 => "x86_64-pc-qnx",
            Arch::Aarch64 => "aarch64-unknown-qnx",
        }
    }

    /// Removes Linux-only link flags that QNX does not need.
    ///
    /// Returns the kept arguments and the removed ones, so callers can
    /// report what was dropped.
    pub fn sanitize_args(args: &[String]) -> (Vec<String>, Vec<String>) {
        let mut kept = Vec::with_capacity(args.len());
        let mut removed = Vec::new();
        for arg in args {
            if REDUNDANT_LIBS.contains(&arg.as_str()) {
                removed.push(arg.clone());
            } else {
                kept.push(arg.clone());
            }
        }
        (kept, removed)
    }

    /// Full `qcc` command for the given arguments.
    ///
    /// Always prepends the `-V` target flag and strips redundant libs.
    pub fn command(&self, args: &[String]) -> CommandSpec {
        let (kept, _) = Self::sanitize_args(args);
        let mut spec = CommandSpec::new(&self.qcc).arg(self.target_flag());
        spec.args.extend(kept);
        spec
    }

    /// Convenience command that compiles one source file to one object.
    pub fn compile_object(&self, source: &Path, object: &Path, extra: &[String]) -> CommandSpec {
        let mut args = vec![
            "-c".to_string(),
            source.to_string_lossy().into_owned(),
            "-o".to_string(),
            object.to_string_lossy().into_owned(),
        ];
        args.extend(extra.iter().cloned());
        self.command(&args)
    }

    /// Reads `qcc --version`, returning the first non-empty line.
    pub async fn version(&self, runner: &dyn Runner) -> Result<String> {
        let spec = CommandSpec::new(&self.qcc)
            .arg("--version")
            .timeout_secs(30);
        let output = runner.run(&spec).await?;
        if output.timed_out {
            bail!("qcc --version timed out after 30s");
        }
        let text = if output.stdout.trim().is_empty() {
            output.stderr
        } else {
            output.stdout
        };
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string)
            .with_context(|| "qcc --version printed nothing; check the SDP installation")
    }

    /// Runs a build command and parses its output.
    pub async fn build(&self, runner: &dyn Runner, spec: &CommandSpec) -> Result<BuildResult> {
        let output = runner.run(spec).await?;
        Ok(BuildResult::from_output(output))
    }

    /// Runs a build and forwards each output line to `sink` while it runs.
    ///
    /// Use this in verbose mode so the user sees compile progress instead of
    /// a frozen cursor (spec 1.2.3 step 3).
    pub async fn build_streaming(
        &self,
        runner: &dyn Runner,
        spec: &CommandSpec,
        sink: LineSink<'_>,
    ) -> Result<BuildResult> {
        let output = runner.run_streaming(spec, sink).await?;
        Ok(BuildResult::from_output(output))
    }
}

/// Outcome of one build attempt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildResult {
    /// True when the command exited with 0 and did not time out.
    pub ok: bool,
    /// Process exit code.
    pub exit_code: Option<i32>,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error.
    pub stderr: String,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// True when the build was killed by its timeout.
    pub timed_out: bool,
    /// Parsed compiler and linker messages.
    pub diagnostics: Vec<Diagnostic>,
}

impl BuildResult {
    /// Parses a finished process result into a build result.
    pub fn from_output(output: ProcessOutput) -> Self {
        let combined = format!("{}\n{}", output.stdout, output.stderr);
        let diagnostics = diagnostics::parse(&combined);
        Self {
            ok: output.success(),
            exit_code: output.exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
            duration_ms: output.duration_ms,
            timed_out: output.timed_out,
            diagnostics,
        }
    }

    /// Error messages only, as stable keys for comparison.
    pub fn error_keys(&self) -> Vec<String> {
        self.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(Diagnostic::key)
            .collect()
    }

    /// Count of errors.
    pub fn error_count(&self) -> usize {
        self.diagnostics.iter().filter(|d| d.is_error()).count()
    }

    /// One-line human summary used in logs and reports.
    pub fn summary(&self) -> String {
        if self.timed_out {
            return "build timed out".to_string();
        }
        if self.ok {
            return format!("build ok in {} ms", self.duration_ms);
        }
        format!(
            "build failed (exit {}, {} error(s))",
            self.exit_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "none".into()),
            self.error_count()
        )
    }
}

/// What changed since the previous attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// First recorded attempt.
    First,
    /// Something changed; keep going.
    Changed,
    /// Same sources and same errors: a fix rule had no effect.
    Stuck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Attempt {
    fingerprint: String,
    errors: Vec<String>,
}

/// Remembers the previous build so the port loop can detect a stall.
///
/// A stall is "same source fingerprint and same error list". Two builds of
/// unchanged sources with different errors is progress, not a stall.
#[derive(Debug, Clone, Default)]
pub struct BuildHistory {
    last: Option<Attempt>,
}

impl BuildHistory {
    /// Creates an empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an attempt and reports whether the loop is stuck.
    pub fn record(&mut self, fingerprint: &str, errors: &[String]) -> Progress {
        let mut sorted = errors.to_vec();
        sorted.sort();

        let progress = match &self.last {
            None => Progress::First,
            Some(last) if last.fingerprint == fingerprint && last.errors == sorted => {
                Progress::Stuck
            }
            Some(_) => Progress::Changed,
        };

        self.last = Some(Attempt {
            fingerprint: fingerprint.to_string(),
            errors: sorted,
        });
        progress
    }
}

/// Fingerprint of all C and C++ sources under `root`.
///
/// Uses path, file length, and modification time. This is cheap on large
/// trees and reliable enough to detect "no source changed".
pub fn source_fingerprint(root: &Path) -> Result<String> {
    const EXTENSIONS: [&str; 8] = ["c", "cc", "cpp", "cxx", "h", "hpp", "hh", "inl"];

    fn walk(dir: &Path, entries: &mut Vec<(String, u64, u64)>) -> Result<()> {
        for entry in
            std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || name == "target" || name == "build" {
                    continue;
                }
                walk(&path, entries)?;
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if EXTENSIONS.contains(&ext) {
                    let meta = entry.metadata()?;
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    entries.push((
                        path.to_string_lossy().replace('\\', "/"),
                        meta.len(),
                        modified,
                    ));
                }
            }
        }
        Ok(())
    }

    let mut entries = Vec::new();
    walk(root, &mut entries)?;
    entries.sort();

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, len, modified) in entries {
        for byte in format!("{path}:{len}:{modified}\n").bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ScriptedRunner;

    #[test]
    fn target_flags_match_qnx_naming() {
        assert_eq!(
            Toolchain::new("qcc", Arch::X86_64).target_flag(),
            "-Vgcc_ntox86_64"
        );
        assert_eq!(
            Toolchain::new("qcc", Arch::Aarch64).target_flag(),
            "-Vgcc_ntoaarch64le"
        );
    }

    #[test]
    fn tool_prefix_and_strip_name() {
        let tc = Toolchain::new("qcc", Arch::Aarch64);
        assert_eq!(tc.target_prefix(), "ntoaarch64le");
        assert_eq!(tc.strip_tool(), "ntoaarch64le-strip");
    }

    #[test]
    fn command_always_carries_target_flag() {
        let tc = Toolchain::new("/opt/qnx/host/usr/bin/qcc", Arch::X86_64);
        let spec = tc.command(&["-c".into(), "main.c".into()]);
        assert_eq!(spec.program, PathBuf::from("/opt/qnx/host/usr/bin/qcc"));
        assert_eq!(spec.args[0], "-Vgcc_ntox86_64");
        assert_eq!(spec.args[1], "-c");
    }

    #[test]
    fn redundant_libs_are_removed_and_reported() {
        let args: Vec<String> = ["-lpthread", "-lrt", "-lm", "-ldl", "-lutil"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (kept, removed) = Toolchain::sanitize_args(&args);
        assert_eq!(kept, vec!["-lm".to_string()]);
        assert_eq!(
            removed,
            vec![
                "-lpthread".to_string(),
                "-lrt".to_string(),
                "-ldl".to_string(),
                "-lutil".to_string()
            ]
        );
    }

    #[test]
    fn compile_object_builds_expected_command() {
        let tc = Toolchain::new("qcc", Arch::X86_64);
        let spec = tc.compile_object(Path::new("src/a.c"), Path::new("build/a.o"), &[]);
        assert_eq!(
            spec.args,
            vec!["-Vgcc_ntox86_64", "-c", "src/a.c", "-o", "build/a.o"]
        );
    }

    #[tokio::test]
    async fn version_returns_first_line() {
        let runner = ScriptedRunner::new(vec![crate::proc::ProcessOutput {
            exit_code: Some(0),
            stdout: "\nqcc 8.0.0 (GCC 12.2)\nmore\n".into(),
            ..Default::default()
        }]);
        let version = Toolchain::new("qcc", Arch::X86_64)
            .version(&runner)
            .await
            .unwrap();
        assert_eq!(version, "qcc 8.0.0 (GCC 12.2)");
    }

    #[tokio::test]
    async fn build_parses_diagnostics_and_failure() {
        let runner = ScriptedRunner::new(vec![crate::proc::ProcessOutput {
            exit_code: Some(1),
            stderr: "src/a.c:4:2: error: unknown type name 'foo_t'".into(),
            ..Default::default()
        }]);
        let tc = Toolchain::new("qcc", Arch::X86_64);
        let result = tc.build(&runner, &tc.command(&[])).await.unwrap();
        assert!(!result.ok);
        assert_eq!(result.error_count(), 1);
        assert!(result.summary().contains("1 error"));
        assert_eq!(result.error_keys().len(), 1);
    }

    #[test]
    fn history_detects_a_stall() {
        let mut history = BuildHistory::new();
        let errors = vec!["a.c:1:error:one".to_string()];
        assert_eq!(history.record("fp1", &errors), Progress::First);
        assert_eq!(history.record("fp1", &errors), Progress::Stuck);
    }

    #[test]
    fn history_treats_new_errors_as_progress() {
        let mut history = BuildHistory::new();
        history.record("fp1", &["a.c:1:error:one".to_string()]);
        let progress = history.record("fp2", &["a.c:2:error:two".to_string()]);
        assert_eq!(progress, Progress::Changed);
    }

    #[test]
    fn history_is_order_insensitive() {
        let mut history = BuildHistory::new();
        history.record("fp", &["a".into(), "b".into()]);
        assert_eq!(
            history.record("fp", &["b".into(), "a".into()]),
            Progress::Stuck
        );
    }

    #[test]
    fn fingerprint_changes_when_a_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.c"), "int main(void){return 0;}").unwrap();
        let first = source_fingerprint(dir.path()).unwrap();

        std::fs::write(dir.path().join("a.c"), "int main(void){return 1;}  ").unwrap();
        let second = source_fingerprint(dir.path()).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn fingerprint_ignores_non_source_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README.md"), "hello").unwrap();
        let first = source_fingerprint(dir.path()).unwrap();
        std::fs::write(dir.path().join("README.md"), "hello again").unwrap();
        assert_eq!(first, source_fingerprint(dir.path()).unwrap());
    }

    #[test]
    fn missing_host_dir_is_a_clear_error() {
        let mut config = Config::default();
        config.qnx.host_dir = Some(PathBuf::from("/no/such/sdp"));
        let err = Toolchain::from_config(&config).unwrap_err();
        assert!(err.to_string().contains("qnx.host_dir is not a directory"));
    }

    #[test]
    fn host_dir_without_qcc_names_the_expected_path() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.qnx.host_dir = Some(dir.path().to_path_buf());
        let err = Toolchain::from_config(&config).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("qcc is missing"), "{text}");
        assert!(text.contains("usr"), "{text}");
    }

    #[test]
    fn missing_qcc_on_path_is_a_clear_error() {
        // Only meaningful when this host has no qcc (the usual case).
        if crate::paths::find_in_path("qcc").is_some() {
            return;
        }
        let err = Toolchain::from_config(&Config::default()).unwrap_err();
        assert!(err.to_string().contains("qcc not found"));
    }
}
