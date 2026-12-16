//! Stage 2 — repository clone (§5.4).
//!
//! Shallow by default (`--depth 1`, §5.4.1; `--full-clone` restores
//! history). The clone runs through the streaming runner so git's
//! `Receiving objects: …` stderr lines become progress notes (§5.4.2
//! — the project shells out to the git CLI by policy, so streamed
//! stderr is the progress seam instead of git2 callbacks).
//!
//! After cloning, the stage verifies the result (§5.4.3: non-empty,
//! clean tree, default branch read from the clone, HEAD SHA
//! recorded) and immediately creates the porting branch
//! `qnx-port/<YYYY-MM-DD>` (§5.4.4) so every later modification —
//! and therefore the eventual patch set — is isolated from upstream.
//!
//! A reused workspace (§5.3.2) with an existing clone skips the
//! clone and resumes on the porting branch.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use foundry_core::git::{Git, port_branch_name};
use foundry_core::proc::{CommandSpec, Runner};

use crate::progress::ProgressReporter;

/// What Stage 2 produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneOutcome {
    /// Clone path (`<workspace>/repo`).
    pub repo_path: PathBuf,
    /// Full SHA of the cloned HEAD (§5.4.3).
    pub sha: String,
    /// Upstream default branch (§5.4.3).
    pub default_branch: String,
    /// Porting branch checked out (§5.4.4).
    pub branch: String,
    /// True when an existing clone was reused instead of cloning.
    pub resumed: bool,
}

/// Why Stage 2 failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloneError {
    /// `git clone` itself failed (network, auth, missing tool…).
    Failed(String),
    /// The repository has no commits to port.
    EmptyRepository,
    /// The clone directory exists but is not a git repository.
    NotARepository(PathBuf),
    /// A fresh clone's working tree is not clean (§5.4.3).
    DirtyAfterClone,
}

impl fmt::Display for CloneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CloneError::Failed(msg) => write!(f, "clone failed: {msg}"),
            CloneError::EmptyRepository => {
                write!(f, "the repository has no commits; there is nothing to port")
            }
            CloneError::NotARepository(path) => write!(
                f,
                "{} exists but is not a git repository; delete the workspace or \
                 start fresh with --yes",
                path.display()
            ),
            CloneError::DirtyAfterClone => write!(
                f,
                "the working tree is dirty immediately after cloning; \
                 the clone may be incomplete — delete the workspace and retry"
            ),
        }
    }
}

impl std::error::Error for CloneError {}

/// Runs Stage 2 against `workspace` (§5.4).
pub async fn clone_repository(
    workspace: &Path,
    source_url: &str,
    full_clone: bool,
    submodules: bool,
    runner: &dyn Runner,
    progress: &dyn ProgressReporter,
) -> Result<CloneOutcome, CloneError> {
    let git = Git::discover().map_err(|e| CloneError::Failed(e.to_string()))?;
    let dest = workspace.join("repo");
    let resumed = dest.exists();

    if resumed {
        let state = git
            .inspect(&dest)
            .map_err(|e| CloneError::Failed(e.to_string()))?;
        if !state.is_repo {
            return Err(CloneError::NotARepository(dest));
        }
        progress.note(&format!(
            "Reusing existing clone at {} ({})",
            dest.display(),
            state.summary()
        ));
    } else {
        // --no-local forces the transport even for path sources;
        // without it git hardlink-copies local clones and silently
        // ignores --depth.
        let mut spec = CommandSpec::new("git").arg("clone").arg("--no-local");
        if !full_clone {
            spec = spec.arg("--depth").arg("1");
        }
        let spec = spec
            .arg(source_url)
            .arg_path(&dest)
            .cwd(workspace)
            .timeout_secs(1800);
        let last_pct = Mutex::new(-1i32);
        let mut sink = |line: &str| {
            if let Some(pct) = parse_receiving_percent(line) {
                let mut last = last_pct.lock().unwrap();
                if pct >= 100 || pct - *last >= 5 {
                    *last = pct;
                    progress.note(&format!("Receiving objects: {pct}%"));
                }
            } else if line.contains("Cloning into") {
                progress.note(line.trim());
            }
        };
        let output = runner
            .run_streaming(&spec, &mut sink)
            .await
            .map_err(|e| CloneError::Failed(e.to_string()))?;
        if !output.success() {
            let detail = {
                let stderr = output.stderr.trim();
                if stderr.is_empty() {
                    output.stdout.trim().to_string()
                } else {
                    stderr.to_string()
                }
            };
            return Err(CloneError::Failed(detail));
        }

        // Submodules (§5.17.2): initialize after cloning so the
        // port sees the full tree. Local-path/file sources need
        // the file-protocol allowance; network sources do not.
        if submodules && dest.join(".gitmodules").is_file() {
            progress.note("Initializing git submodules…");
            let local_source =
                Path::new(source_url).exists() || source_url.starts_with("file://");
            let mut spec = CommandSpec::new("git");
            if local_source {
                spec = spec.arg("-c").arg("protocol.file.allow=always");
            }
            let spec = spec
                .arg("submodule")
                .arg("update")
                .arg("--init")
                .cwd(&dest)
                .timeout_secs(1800);
            let output = runner
                .run(&spec)
                .await
                .map_err(|e| CloneError::Failed(e.to_string()))?;
            if !output.success() {
                let detail = {
                    let stderr = output.stderr.trim();
                    if stderr.is_empty() {
                        output.stdout.trim().to_string()
                    } else {
                        stderr.to_string()
                    }
                };
                return Err(CloneError::Failed(format!(
                    "submodule initialization failed: {detail}"
                )));
            }
        }
    }

    // Post-clone verification (§5.4.3).
    let sha = git
        .head_sha(&dest)
        .map_err(|_| CloneError::EmptyRepository)?;
    let state = git
        .inspect(&dest)
        .map_err(|e| CloneError::Failed(e.to_string()))?;
    if !resumed && (state.dirty || state.untracked > 0) {
        return Err(CloneError::DirtyAfterClone);
    }
    let default_branch = git
        .default_branch(&dest)
        .map_err(|e| CloneError::Failed(e.to_string()))?;

    // Porting branch (§5.4.4).
    let branch = port_branch_name(&chrono::Local::now().format("%Y-%m-%d").to_string());
    let current = git.current_branch(&dest).unwrap_or_default();
    if current != branch {
        match git.create_branch(&dest, &branch) {
            Ok(()) => progress.note(&format!("Created porting branch {branch}")),
            Err(_) => {
                // Branch from a previous run: resume on it.
                git.checkout(&dest, &branch)
                    .map_err(|e| CloneError::Failed(e.to_string()))?;
                progress.note(&format!("Resuming porting branch {branch}"));
            }
        }
    }

    Ok(CloneOutcome {
        repo_path: dest,
        sha,
        default_branch,
        branch,
        resumed,
    })
}

/// Extracts the percent from a git progress line such as
/// `Receiving objects:  42% (123/290), 1.2 MiB | 3.4 MiB/s`.
/// Returns `None` for lines that are not object-receiving progress.
pub fn parse_receiving_percent(line: &str) -> Option<i32> {
    let rest = line.strip_prefix("Receiving objects:")?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::PlainProgress;
    use foundry_core::proc::{ProcessOutput, SystemRunner};
    use std::path::Path;

    fn make_fixture(dir: &Path, commits: u32) -> PathBuf {
        let git = Git::with_bin("git");
        git.init(dir).unwrap();
        for i in 0..commits {
            let file = dir.join(format!("file{i}.c"));
            std::fs::write(&file, format!("// commit {i}\n")).unwrap();
            git.stage(dir, &[file]).unwrap();
            git.commit(dir, &format!("commit {i}"), Some(("Test", "t@example.com")))
                .unwrap();
        }
        dir.to_path_buf()
    }

    fn commit_count(dir: &Path) -> String {
        let out = std::process::Command::new("git")
            .args(["rev-list", "--count", "HEAD"])
            .current_dir(dir)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[tokio::test]
    async fn shallow_clone_creates_port_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let src = make_fixture(&tmp.path().join("src"), 3);
        let workspace = tmp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let progress = PlainProgress::new(false);

        let outcome = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .expect("clone succeeds");

        assert!(!outcome.resumed);
        assert_eq!(commit_count(&outcome.repo_path), "1", "shallow = depth 1");
        assert!(outcome.branch.starts_with("qnx-port/"), "{}", outcome.branch);
        let git = Git::with_bin("git");
        assert_eq!(
            git.current_branch(&outcome.repo_path).unwrap(),
            outcome.branch
        );
        assert_eq!(outcome.sha.len(), 40);
        assert_eq!(outcome.default_branch, "main");
    }

    #[tokio::test]
    async fn full_clone_keeps_history() {
        let tmp = tempfile::tempdir().unwrap();
        let src = make_fixture(&tmp.path().join("src"), 3);
        let workspace = tmp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let progress = PlainProgress::new(false);

        let outcome = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            true,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .expect("full clone succeeds");
        assert_eq!(commit_count(&outcome.repo_path), "3");
    }

    #[tokio::test]
    async fn reuse_skips_clone_and_resumes_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let src = make_fixture(&tmp.path().join("src"), 1);
        let workspace = tmp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let progress = PlainProgress::new(false);

        let first = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap();
        let second = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap();
        assert!(second.resumed);
        assert_eq!(first.sha, second.sha);
        assert_eq!(first.branch, second.branch);

        // Switch away from the porting branch: the next run must
        // resume onto it via checkout (branch already exists).
        let git = Git::with_bin("git");
        git.checkout(&second.repo_path, "main").unwrap();
        let third = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap();
        assert!(third.resumed);
        assert_eq!(
            git.current_branch(&third.repo_path).unwrap(),
            third.branch
        );
    }

    #[tokio::test]
    async fn empty_repository_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("empty");
        Git::with_bin("git").init(&src).unwrap();
        let workspace = tmp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let progress = PlainProgress::new(false);

        let err = clone_repository(
            &workspace,
            src.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap_err();
        assert_eq!(err, CloneError::EmptyRepository);
    }

    fn git_cmd(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[tokio::test]
    async fn submodules_initialized_unless_opted_out() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = make_fixture(&tmp.path().join("inner"), 1);
        let outer_dir = tmp.path().join("outer");
        let git = Git::with_bin("git");
        git.init(&outer_dir).unwrap();
        std::fs::write(outer_dir.join("app.c"), "int main(void){return 0;}\n").unwrap();
        git_cmd(
            &outer_dir,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                inner.to_str().unwrap(),
                "vendor/inner",
            ],
        );
        git.stage(&outer_dir, &[outer_dir.join("app.c"), outer_dir.join(".gitmodules")])
            .unwrap();
        git.commit(&outer_dir, "outer with submodule", Some(("Test", "t@example.com")))
            .unwrap();

        // Default: initialised.
        let progress = PlainProgress::new(false);
        let ws1 = tmp.path().join("ws1");
        std::fs::create_dir_all(&ws1).unwrap();
        let outcome = clone_repository(
            &ws1,
            outer_dir.to_str().unwrap(),
            false,
            true,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap();
        assert!(outcome.repo_path.join("vendor/inner/file0.c").is_file());

        // --no-submodules: skipped.
        let ws2 = tmp.path().join("ws2");
        std::fs::create_dir_all(&ws2).unwrap();
        let outcome2 = clone_repository(
            &ws2,
            outer_dir.to_str().unwrap(),
            false,
            false,
            &SystemRunner,
            &progress,
        )
        .await
        .unwrap();
        assert!(!outcome2.repo_path.join("vendor/inner/file0.c").is_file());
    }

    #[test]
    fn progress_line_parsing() {
        assert_eq!(
            parse_receiving_percent("Receiving objects:  42% (123/290), 1.2 MiB | 3.4 MiB/s"),
            Some(42)
        );
        assert_eq!(parse_receiving_percent("Receiving objects: 100% (290/290)"), Some(100));
        assert_eq!(parse_receiving_percent("Cloning into 'repo'..."), None);
        assert_eq!(parse_receiving_percent("remote: Counting objects: 5"), None);
    }

    /// Silence unused warnings for the runner type used through the
    /// trait object in the tests above.
    #[allow(dead_code)]
    fn _runner_type(_: &SystemRunner) -> ProcessOutput {
        ProcessOutput {
            exit_code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
            duration_ms: 0,
            timed_out: false,
        }
    }
}
