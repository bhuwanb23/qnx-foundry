//! Git operations for the porting workflow.
//!
//! Clone, branch, stage, commit, and produce a patch set plus a pull
//! request description. Implemented on the `git` command line.
//!
//! Why not `git2` (libgit2): it needs native headers, which breaks clean
//! builds on hosts without a C toolchain. The API here is deliberately
//! small (`Git` methods), so a libgit2 backend can replace the internals
//! later without touching callers. See `docs/dev-environment.md`.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

/// One fix applied by the porting loop, for commit messages and reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFix {
    /// Rule identifier from the rules database.
    pub rule_id: String,
    /// File the rule changed.
    pub file: String,
    /// What changed, in one sentence.
    pub description: String,
}

/// State of a working tree before foundry touches it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoState {
    /// True when the path is inside a git work tree.
    pub is_repo: bool,
    /// Current branch name.
    pub branch: Option<String>,
    /// True when tracked files have uncommitted changes.
    pub dirty: bool,
    /// Number of untracked files.
    pub untracked: usize,
    /// In-progress operation such as `rebase` or `merge`.
    pub operation: Option<String>,
}

impl RepoState {
    /// Refuses to operate when a merge or rebase is in progress.
    pub fn ensure_operable(&self) -> Result<()> {
        if !self.is_repo {
            bail!("not a git repository");
        }
        if let Some(op) = &self.operation {
            bail!("a git {op} is in progress; finish or abort it before running foundry");
        }
        Ok(())
    }

    /// One-line summary for logs.
    pub fn summary(&self) -> String {
        if !self.is_repo {
            return "not a git repository".to_string();
        }
        format!(
            "branch {} ({} tracked change(s), {} untracked)",
            self.branch.as_deref().unwrap_or("detached"),
            if self.dirty { "some" } else { "no" },
            self.untracked
        )
    }
}

/// Thin wrapper around the `git` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Git {
    bin: PathBuf,
}

impl Git {
    /// Finds `git` on `PATH`.
    pub fn discover() -> Result<Self> {
        let bin = crate::paths::find_in_path("git")
            .with_context(|| "git not found on PATH; install git 2.40 or newer")?;
        Ok(Self { bin })
    }

    /// Uses an explicit binary (tests).
    pub fn with_bin(bin: impl Into<PathBuf>) -> Self {
        Self { bin: bin.into() }
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        let output = std::process::Command::new(&self.bin)
            .args(args)
            .current_dir(cwd)
            .output()
            .with_context(|| format!("could not run git in {}", cwd.display()))?;
        if !output.status.success() {
            bail!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn run_raw(&self, cwd: &Path, args: &[&str]) -> Result<std::process::Output> {
        std::process::Command::new(&self.bin)
            .args(args)
            .current_dir(cwd)
            .output()
            .with_context(|| format!("could not run git in {}", cwd.display()))
    }

    /// Initialises a repository with `main` as the branch (tests, fixtures).
    pub fn init(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        self.run_in(dir, &["init", "-b", "main"])?;
        Ok(())
    }

    /// Clones `url` into `dest`.
    ///
    /// The URL is checked first, so a mistyped path fails with a clear
    /// message instead of a git error.
    pub fn clone(&self, url: &str, dest: &Path, shallow: bool) -> Result<()> {
        if !is_git_url(url) && !Path::new(url).is_dir() {
            bail!(
                "'{url}' is not a git remote URL; use https://host/owner/repo, git@host:owner/repo, \
                 or a path to a local repository"
            );
        }
        if dest.exists() {
            bail!("clone destination already exists: {}", dest.display());
        }
        let parent = dest
            .parent()
            .with_context(|| "clone destination has no parent directory")?;
        std::fs::create_dir_all(parent)?;

        let dest_str = dest.to_string_lossy().into_owned();
        let mut args: Vec<&str> = vec!["clone"];
        if shallow {
            args.push("--depth");
            args.push("1");
        }
        args.push(url);
        args.push(&dest_str);
        self.run_in(parent, &args)?;
        Ok(())
    }

    /// Reads one git config value, for example `user.name`.
    ///
    /// Returns `None` when the key is unset or git fails. The extra
    /// args let callers pick a scope, for example `--global`.
    pub fn config_get(&self, cwd: &Path, key: &str, extra: &[&str]) -> Option<String> {
        let mut args: Vec<&str> = vec!["config"];
        args.extend(extra.iter().copied());
        args.push(key);
        let out = self.run_in(cwd, &args).ok()?;
        let value = out.trim();
        (!value.is_empty()).then(|| value.to_string())
    }

    /// Name of the checked-out branch.
    pub fn current_branch(&self, repo: &Path) -> Result<String> {
        self.run_in(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
    }

    /// Default branch of the cloned repository.
    ///
    /// Asks `origin/HEAD` first, then falls back to the checked-out branch,
    /// then to `main`. Never assumes `main` when the repository says more.
    pub fn default_branch(&self, repo: &Path) -> Result<String> {
        if let Ok(text) = self.run_in(
            repo,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        ) {
            if let Some(name) = text.strip_prefix("origin/") {
                return Ok(name.to_string());
            }
        }
        if let Ok(text) = self.current_branch(repo) {
            if text != "HEAD" && !text.is_empty() {
                return Ok(text);
            }
        }
        Ok("main".to_string())
    }

    /// Creates and checks out `name` from the current HEAD.
    pub fn create_branch(&self, repo: &Path, name: &str) -> Result<()> {
        self.run_in(repo, &["checkout", "-b", name])?;
        Ok(())
    }

    /// Checks out an existing branch (resume a previous run).
    pub fn checkout(&self, repo: &Path, name: &str) -> Result<()> {
        self.run_in(repo, &["checkout", name])?;
        Ok(())
    }

    /// Full SHA of HEAD. Fails on an empty repository (unborn branch),
    /// which is how callers detect "cloned but has no commits".
    pub fn head_sha(&self, repo: &Path) -> Result<String> {
        self.run_in(repo, &["rev-parse", "HEAD"])
    }

    /// Discards working-tree changes to one file, restoring the
    /// indexed/committed version (`git checkout -- <path>`). Used by
    /// the port loop's regression handler (§5.11.3) to revert a
    /// single file without touching the rest of the tree.
    pub fn restore_file(&self, repo: &Path, path: &Path) -> Result<()> {
        let path_str = path.to_string_lossy();
        self.run_in(repo, &["checkout", "--", &path_str])?;
        Ok(())
    }

    /// Files with tracked modifications or additions.
    pub fn changed_files(&self, repo: &Path) -> Result<Vec<PathBuf>> {
        let text = self.run_in(repo, &["diff", "--name-only", "HEAD"])?;
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
    }

    /// Stages exactly the given files.
    pub fn stage(&self, repo: &Path, files: &[PathBuf]) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let mut args = vec!["add", "--"];
        let owned: Vec<String> = files
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect();
        args.extend(owned.iter().map(String::as_str));
        self.run_in(repo, &args)?;
        Ok(())
    }

    /// Commits the staged changes and returns the new commit id.
    pub fn commit(
        &self,
        repo: &Path,
        message: &str,
        author: Option<(&str, &str)>,
    ) -> Result<String> {
        let mut args: Vec<String> = Vec::new();
        if let Some((name, email)) = author {
            args.push("-c".into());
            args.push(format!("user.name={name}"));
            args.push("-c".into());
            args.push(format!("user.email={email}"));
        }
        args.push("commit".into());
        args.push("-m".into());
        args.push(message.to_string());

        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_in(repo, &borrowed)?;
        self.run_in(repo, &["rev-parse", "HEAD"])
    }

    /// Commit id of the merge base between `base` and `HEAD`.
    pub fn merge_base(&self, repo: &Path, base: &str) -> Result<String> {
        self.run_in(repo, &["merge-base", base, "HEAD"])
    }

    /// Writes one `.patch` file per commit in `range` and returns their paths.
    pub fn format_patch(&self, repo: &Path, range: &str, out_dir: &Path) -> Result<Vec<PathBuf>> {
        std::fs::create_dir_all(out_dir)?;
        let out_str = out_dir.to_string_lossy().into_owned();
        self.run_in(repo, &["format-patch", "-o", &out_str, range])?;

        let mut patches: Vec<PathBuf> = std::fs::read_dir(out_dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("patch"))
            .collect();
        patches.sort();
        if patches.is_empty() {
            bail!("git format-patch produced no files for range {range}");
        }
        Ok(patches)
    }

    /// Full unified diff text for `range` (combined single patch,
    /// §5.14.3). Empty string when the range changes nothing.
    pub fn diff_range(&self, repo: &Path, range: &str) -> Result<String> {
        self.run_in(repo, &["diff", "--binary", range])
    }

    /// Inspects the working tree, merge, and rebase state.
    pub fn inspect(&self, repo: &Path) -> Result<RepoState> {
        if !repo.is_dir() {
            return Ok(RepoState::default());
        }
        let inside = self.run_raw(repo, &["rev-parse", "--is-inside-work-tree"])?;
        if !inside.status.success() {
            return Ok(RepoState::default());
        }

        let branch = self
            .run_in(repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .ok();
        let status = self
            .run_in(repo, &["status", "--porcelain"])
            .unwrap_or_default();
        let untracked = status.lines().filter(|line| line.starts_with("??")).count();
        let dirty = status
            .lines()
            .any(|line| !line.trim().is_empty() && !line.starts_with("??"));

        Ok(RepoState {
            is_repo: true,
            branch,
            dirty,
            untracked,
            operation: detect_operation(repo),
        })
    }
}

fn detect_operation(repo: &Path) -> Option<String> {
    let git_dir = repo.join(".git");
    if git_dir.join("rebase-merge").is_dir() || git_dir.join("rebase-apply").is_dir() {
        return Some("rebase".to_string());
    }
    if git_dir.join("MERGE_HEAD").is_file() {
        return Some("merge".to_string());
    }
    if git_dir.join("CHERRY_PICK_HEAD").is_file() {
        return Some("cherry-pick".to_string());
    }
    if git_dir.join("REVERT_HEAD").is_file() {
        return Some("revert".to_string());
    }
    None
}

/// Branch name for a porting run, for example `qnx-port/2026-12-14`.
pub fn port_branch_name(date: &str) -> String {
    format!("qnx-port/{date}")
}

/// Branch name for a migration run, for example `qnx-migrate/2026-12-14`.
pub fn migrate_branch_name(date: &str) -> String {
    format!("qnx-migrate/{date}")
}

/// True when `url` can be handed to `git clone`.
///
/// Accepts `https://`, `http://`, `ssh://`, `git://` and `file://` URLs, plus
/// the scp-like `git@host:owner/repo` form.
pub fn is_git_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return false;
    }
    for scheme in ["https://", "http://", "ssh://", "git://", "file://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            return !rest.trim_matches('/').is_empty();
        }
    }
    // scp-like: something@host:path
    match url.split_once(':') {
        Some((authority, path)) => {
            authority.contains('@')
                && !authority.starts_with('/')
                && !path.trim().is_empty()
                && !path.starts_with("//")
        }
        None => false,
    }
}

/// Repository name taken from a remote URL, for example `spdlog`.
pub fn repo_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let tail = trimmed.rsplit(['/', ':']).next().unwrap_or("repository");
    let name = tail.strip_suffix(".git").unwrap_or(tail);
    if name.is_empty() {
        "repository".to_string()
    } else {
        name.to_string()
    }
}

/// Clone destination: `<base>/workspaces/<repo>-<stamp>`.
///
/// The stamp keeps runs apart; reused workspaces are the caller's choice.
pub fn workspace_path(base: &Path, url: &str, stamp: &str) -> PathBuf {
    let safe: String = repo_name(url)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    base.join("workspaces").join(format!("{safe}-{stamp}"))
}

/// Commit message for one auto-fix iteration.
pub fn commit_message(iteration: u32, fixes: &[AppliedFix]) -> String {
    let subject = format!("fix(qnx): port to QNX 8.0 - iteration {iteration}");
    if fixes.is_empty() {
        return subject;
    }

    let mut body = String::new();
    for fix in fixes {
        body.push_str(&format!(
            "- {} ({}): {}\n",
            fix.rule_id, fix.file, fix.description
        ));
    }
    body.push_str(&format!(
        "\nQNX-Foundry-Version: {}\n",
        env!("CARGO_PKG_VERSION")
    ));
    format!("{subject}\n\n{body}")
}

/// Markdown pull request description for an upstream project.
///
/// `tested` must only be true when a real build and QEMU run happened;
/// the text says so explicitly.
pub fn pr_description(project: &str, arch: &str, fixes: &[AppliedFix], tested: bool) -> String {
    let count = fixes.len();
    let mut out = String::new();
    out.push_str("## Add QNX 8.0 support\n\n");
    out.push_str(&format!(
        "This project does not currently build on QNX 8.0 due to {count} portability issue(s).\n"
    ));
    out.push_str("This change makes it build with the QNX 8.0 toolchain (`qcc`).\n\n");

    out.push_str("### Changes\n\n");
    if fixes.is_empty() {
        out.push_str("_No fixes recorded._\n");
    } else {
        for fix in fixes {
            out.push_str(&format!(
                "- Replace or guard `{}` in `{}`: {}\n",
                fix.rule_id, fix.file, fix.description
            ));
        }
    }
    out.push('\n');

    out.push_str("### Testing\n\n");
    if tested {
        out.push_str(&format!(
            "- Built with `qcc` (QNX 8.0) targeting {arch}.\n- Smoke test passed on a QEMU QNX guest.\n"
        ));
    } else {
        out.push_str(
            "- Build with `qcc` (QNX 8.0) and run the test suite on a QEMU QNX guest before merging.\n",
        );
    }
    out.push('\n');

    out.push_str("### About QNX\n\n");
    out.push_str(
        "QNX is a commercial real-time operating system used in automotive, medical, and \
         industrial systems. QNX 8.0 is POSIX-certified, so most portable C and C++ code \
         builds with small adjustments.\n\n",
    );

    out.push_str("### Notes\n\n");
    out.push_str(&format!(
        "Generated by QNX Foundry for `{project}`. Review each change; rule descriptions are \
         suggestions, not guarantees.\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git() -> Git {
        Git::discover().expect("git must be installed for these tests")
    }

    fn init_repo(dir: &Path) -> Git {
        let git = git();
        git.init(dir).unwrap();
        let readme = dir.join("README.md");
        std::fs::write(&readme, "# demo\n").unwrap();
        git.stage(dir, &[PathBuf::from("README.md")]).unwrap();
        git.commit(
            dir,
            "chore: initial commit",
            Some(("Test", "test@example.com")),
        )
        .unwrap();
        git
    }

    #[test]
    fn branch_names_follow_the_convention() {
        assert_eq!(port_branch_name("2026-12-14"), "qnx-port/2026-12-14");
        assert_eq!(migrate_branch_name("2026-12-14"), "qnx-migrate/2026-12-14");
    }

    #[test]
    fn git_urls_are_checked_before_cloning() {
        assert!(is_git_url("https://github.com/gabime/spdlog.git"));
        assert!(is_git_url("http://git.example.org/x.git"));
        assert!(is_git_url("ssh://git@host/owner/repo"));
        assert!(is_git_url("git@github.com:gabime/spdlog.git"));
        assert!(is_git_url("file:///tmp/repo"));

        assert!(!is_git_url(""));
        assert!(!is_git_url("spdlog"));
        assert!(!is_git_url("not a url"));
        assert!(!is_git_url("https://"));
        assert!(!is_git_url("C:\\repos\\spdlog"));
    }

    #[test]
    fn workspace_path_uses_repo_name_and_stamp() {
        let base = Path::new("/data/qnx-foundry");
        let path = workspace_path(
            base,
            "https://github.com/gabime/spdlog.git",
            "2026-12-14T10-00-00",
        );
        assert_eq!(
            path,
            Path::new("/data/qnx-foundry/workspaces/spdlog-2026-12-14T10-00-00")
        );
        let scp = workspace_path(base, "git@github.com:owner/my.repo.git", "s1");
        assert_eq!(scp, Path::new("/data/qnx-foundry/workspaces/my-repo-s1"));
    }

    #[test]
    fn repo_name_strips_git_suffix_and_slashes() {
        assert_eq!(repo_name("https://github.com/a/b/c.git"), "c");
        assert_eq!(repo_name("git@host:owner/repo"), "repo");
        assert_eq!(repo_name("https://github.com/a/b/"), "b");
    }

    #[test]
    fn clone_refuses_a_non_git_url() {
        let git = Git::discover().unwrap();
        let err = git
            .clone("spdlog", Path::new("target-tmp-clone"), true)
            .unwrap_err();
        assert!(err.to_string().contains("not a git remote URL"));
    }

    /// Real network check for the DoD line "clones a public GitHub reproduction".
    ///
    /// `#[ignore]` keeps CI offline-safe; run it by hand with
    /// `cargo test -p foundry-core clone_public -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs network access to github.com"]
    fn clone_public_github_repository() {
        let dir = tempfile::tempdir().unwrap();
        let git = Git::discover().unwrap();
        let dest = workspace_path(
            dir.path(),
            "https://github.com/octocat/Hello-World.git",
            "dod",
        );
        git.clone("https://github.com/octocat/Hello-World.git", &dest, true)
            .unwrap();

        let state = git.inspect(&dest).unwrap();
        assert!(state.is_repo);
        assert_eq!(git.default_branch(&dest).unwrap(), "master");
        assert!(dest.join("README").is_file());
        println!("cloned into {}", dest.display());
    }

    #[test]
    fn default_branch_falls_back_to_the_checked_out_branch() {
        let dir = tempfile::tempdir().unwrap();
        let git = init_repo(dir.path());
        assert_eq!(git.default_branch(dir.path()).unwrap(), "main");
    }

    #[test]
    fn commit_message_lists_each_fix() {
        let fixes = vec![AppliedFix {
            rule_id: "qnx-header-epoll".into(),
            file: "src/net.c".into(),
            description: "use poll instead of epoll".into(),
        }];
        let message = commit_message(2, &fixes);
        assert!(message.starts_with("fix(qnx): port to QNX 8.0 - iteration 2"));
        assert!(message.contains("qnx-header-epoll (src/net.c)"));
        assert!(message.contains("QNX-Foundry-Version"));
    }

    #[test]
    fn commit_message_without_fixes_stays_short() {
        assert_eq!(
            commit_message(1, &[]),
            "fix(qnx): port to QNX 8.0 - iteration 1"
        );
    }

    #[test]
    fn pr_description_states_untested_honestly() {
        let fixes = vec![AppliedFix {
            rule_id: "qnx-header-epoll".into(),
            file: "src/net.c".into(),
            description: "use poll".into(),
        }];
        let text = pr_description("demo", "x86_64", &fixes, false);
        assert!(text.contains("## Add QNX 8.0 support"));
        assert!(text.contains("Review"));
        assert!(text.contains("before merging"));
        assert!(!text.contains("Smoke test passed"));
    }

    #[test]
    fn pr_description_mentions_smoke_test_when_tested() {
        let text = pr_description("demo", "aarch64", &[], true);
        assert!(text.contains("Smoke test passed"));
        assert!(text.contains("aarch64"));
    }

    #[test]
    fn init_inspect_stage_commit_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let git = init_repo(dir.path());

        let state = git.inspect(dir.path()).unwrap();
        assert!(state.is_repo);
        assert_eq!(state.branch.as_deref(), Some("main"));
        assert!(!state.dirty);
        state.ensure_operable().unwrap();

        std::fs::write(dir.path().join("main.c"), "int main(void){return 0;}").unwrap();
        let state = git.inspect(dir.path()).unwrap();
        assert_eq!(state.untracked, 1);
        assert!(!state.dirty);

        git.stage(dir.path(), &[PathBuf::from("main.c")]).unwrap();
        let hash = git
            .commit(
                dir.path(),
                "feat: add main",
                Some(("Test", "test@example.com")),
            )
            .unwrap();
        assert_eq!(hash.len(), 40);
        assert!(!git.inspect(dir.path()).unwrap().dirty);
    }

    #[test]
    fn changed_files_lists_modifications() {
        let dir = tempfile::tempdir().unwrap();
        let git = init_repo(dir.path());
        std::fs::write(dir.path().join("README.md"), "# demo changed\n").unwrap();
        let files = git.changed_files(dir.path()).unwrap();
        assert_eq!(files, vec![PathBuf::from("README.md")]);
    }

    #[test]
    fn create_branch_then_format_patch() {
        let dir = tempfile::tempdir().unwrap();
        let git = init_repo(dir.path());
        let base = git.current_branch(dir.path()).unwrap();

        git.create_branch(dir.path(), &port_branch_name("2026-12-14"))
            .unwrap();
        assert_eq!(
            git.current_branch(dir.path()).unwrap(),
            "qnx-port/2026-12-14"
        );

        std::fs::write(dir.path().join("fix.c"), "/* qnx */\n").unwrap();
        git.stage(dir.path(), &[PathBuf::from("fix.c")]).unwrap();
        git.commit(
            dir.path(),
            &commit_message(
                1,
                &[AppliedFix {
                    rule_id: "qnx-header-epoll".into(),
                    file: "fix.c".into(),
                    description: "guard epoll include".into(),
                }],
            ),
            Some(("Test", "test@example.com")),
        )
        .unwrap();

        let merge_base = git.merge_base(dir.path(), &base).unwrap();
        let out = dir.path().join("patches");
        let patches = git
            .format_patch(dir.path(), &format!("{merge_base}..HEAD"), &out)
            .unwrap();
        assert_eq!(patches.len(), 1);
        let text = std::fs::read_to_string(&patches[0]).unwrap();
        assert!(text.contains("Subject: [PATCH] fix(qnx)"));
    }

    #[test]
    fn clone_of_a_local_repository_works() {
        let source = tempfile::tempdir().unwrap();
        init_repo(source.path());

        let target = tempfile::tempdir().unwrap();
        let dest = target.path().join("clone");
        let url = source.path().to_string_lossy().into_owned();
        git().clone(&url, &dest, true).unwrap();
        assert!(dest.join("README.md").is_file());
    }

    #[test]
    fn clone_refuses_existing_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("exists");
        std::fs::create_dir(&dest).unwrap();
        let err = git().clone("https://example.invalid/repo.git", &dest, true);
        assert!(err.unwrap_err().to_string().contains("already exists"));
    }

    #[test]
    fn merge_conflict_state_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let git = init_repo(dir.path());
        std::fs::write(dir.path().join(".git").join("MERGE_HEAD"), "abc").unwrap();
        let state = git.inspect(dir.path()).unwrap();
        assert_eq!(state.operation.as_deref(), Some("merge"));
        assert!(state.ensure_operable().is_err());
    }

    #[test]
    fn non_repo_inspection_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let state = git().inspect(dir.path()).unwrap();
        assert!(!state.is_repo);
        assert!(state.ensure_operable().is_err());
    }
}
