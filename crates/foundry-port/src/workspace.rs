//! Persistent porting workspaces (§5.3.2).
//!
//! Each repository gets `~/.local/share/qnx-foundry/workspaces/
//! <repo>-<url-hash>/` (via [`Paths::workspaces_dir`]). The hash keeps
//! two repositories that share a name but live on different hosts
//! apart. Re-running the porter on an existing workspace is the
//! user's call: reuse it, start fresh (delete + recreate), or abort.
//! Deletion is never implicit — the caller supplies the decision
//! through a prompter closure, and `--yes` maps to fresh in the CLI.

use std::fmt;
use std::path::{Path, PathBuf};

use foundry_core::paths::Paths;

use crate::validate::RepoRef;

/// What to do with an already-existing workspace (§5.3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceChoice {
    /// Continue from where the previous run left off.
    Reuse,
    /// Delete the workspace and start over.
    Fresh,
    /// Stop without touching anything.
    Abort,
}

/// Why workspace preparation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    /// The workspace exists and no prompter was supplied (non-
    /// interactive run without `--yes`).
    NeedsDecision(PathBuf),
    /// The user chose to abort.
    Aborted(PathBuf),
    /// A filesystem operation failed.
    Io(String),
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkspaceError::NeedsDecision(dir) => write!(
                f,
                "workspace {} already exists; re-run interactively to reuse or \
                 recreate it, or pass --yes to start fresh",
                dir.display()
            ),
            WorkspaceError::Aborted(dir) => {
                write!(f, "aborted; workspace {} left untouched", dir.display())
            }
            WorkspaceError::Io(why) => write!(f, "workspace error: {why}"),
        }
    }
}

impl std::error::Error for WorkspaceError {}

/// FNV-1a 64-bit hash, hex-formatted by callers. A non-cryptographic
/// disambiguator for directory names only — it never needs to resist
/// attackers, just keep same-named repositories apart.
fn fnv1a64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// `<repo>-<hash>` directory name for a repository (§5.3.2).
pub fn workspace_dir_name(repo: &RepoRef) -> String {
    format!(
        "{}-{:016x}",
        repo.name,
        fnv1a64(repo.canonical_url.as_bytes())
    )
}

/// Ensures the workspace directory for `dir_name` under `root` exists
/// and returns its path, applying the existing-workspace policy.
///
/// `prompter` is consulted only when the directory already exists;
/// passing `None` there makes an existing workspace an error rather
/// than a guess.
pub fn prepare_workspace(
    root: &Path,
    dir_name: &str,
    prompter: Option<&dyn Fn(&Path) -> WorkspaceChoice>,
) -> Result<PathBuf, WorkspaceError> {
    if dir_name.contains('/') || dir_name.contains('\\') || dir_name.contains("..") {
        return Err(WorkspaceError::Io(format!(
            "invalid workspace name '{dir_name}'"
        )));
    }
    let dir = root.join(dir_name);
    if !dir.exists() {
        std::fs::create_dir_all(&dir)
            .map_err(|e| WorkspaceError::Io(format!("could not create {}: {e}", dir.display())))?;
        return Ok(dir);
    }

    let choice = match prompter {
        Some(prompt) => prompt(&dir),
        None => return Err(WorkspaceError::NeedsDecision(dir)),
    };
    match choice {
        WorkspaceChoice::Reuse => Ok(dir),
        WorkspaceChoice::Abort => Err(WorkspaceError::Aborted(dir)),
        WorkspaceChoice::Fresh => {
            // Deletion guard: only ever remove a directory that sits
            // directly under the workspaces root.
            let root_canon = std::fs::canonicalize(root).map_err(|e| {
                WorkspaceError::Io(format!("could not resolve {}: {e}", root.display()))
            })?;
            let dir_canon = std::fs::canonicalize(&dir).map_err(|e| {
                WorkspaceError::Io(format!("could not resolve {}: {e}", dir.display()))
            })?;
            if dir_canon.parent() != Some(root_canon.as_path()) {
                return Err(WorkspaceError::Io(format!(
                    "refusing to delete {}: it is not directly under {}",
                    dir.display(),
                    root.display()
                )));
            }
            std::fs::remove_dir_all(&dir).map_err(|e| {
                WorkspaceError::Io(format!("could not delete {}: {e}", dir.display()))
            })?;
            std::fs::create_dir_all(&dir).map_err(|e| {
                WorkspaceError::Io(format!("could not recreate {}: {e}", dir.display()))
            })?;
            Ok(dir)
        }
    }
}

/// The workspaces root for this installation (§5.3.2).
pub fn workspaces_root(paths: &Paths) -> PathBuf {
    paths.workspaces_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::parse_repo_url;

    fn repo(url: &str) -> RepoRef {
        parse_repo_url(url).unwrap()
    }

    #[test]
    fn dir_name_is_repo_plus_hash() {
        let name = workspace_dir_name(&repo("https://github.com/gabime/spdlog"));
        assert!(name.starts_with("spdlog-"), "{name}");
        assert_eq!(name.len(), "spdlog-".len() + 16, "{name}");
    }

    #[test]
    fn same_name_different_hosts_get_different_dirs() {
        let a = workspace_dir_name(&repo("https://github.com/gabime/spdlog"));
        let b = workspace_dir_name(&repo("https://gitlab.com/gabime/spdlog"));
        let c = workspace_dir_name(&repo("https://github.com/other/spdlog"));
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn https_and_ssh_spellings_share_a_workspace() {
        let a = workspace_dir_name(&repo("https://github.com/gabime/spdlog.git"));
        let b = workspace_dir_name(&repo("git@github.com:gabime/spdlog"));
        assert_eq!(a, b);
    }

    #[test]
    fn creates_missing_workspace_without_prompting() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("workspaces");
        let dir = prepare_workspace(&root, "spdlog-deadbeef", None).unwrap();
        assert!(dir.is_dir());
        assert_eq!(dir.parent(), Some(root.as_path()));
    }

    #[test]
    fn existing_workspace_without_prompter_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        prepare_workspace(root, "ws", None).unwrap();
        let err = prepare_workspace(root, "ws", None).unwrap_err();
        assert!(matches!(err, WorkspaceError::NeedsDecision(_)), "{err}");
    }

    #[test]
    fn reuse_keeps_contents() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = prepare_workspace(root, "ws", None).unwrap();
        std::fs::write(dir.join("marker"), "keep me").unwrap();
        let again = prepare_workspace(root, "ws", Some(&|_| WorkspaceChoice::Reuse)).unwrap();
        assert_eq!(again.join("marker").exists(), true);
    }

    #[test]
    fn fresh_recreates_empty_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = prepare_workspace(root, "ws", None).unwrap();
        std::fs::write(dir.join("marker"), "gone").unwrap();
        let again = prepare_workspace(root, "ws", Some(&|_| WorkspaceChoice::Fresh)).unwrap();
        assert!(again.is_dir());
        assert!(!again.join("marker").exists());
    }

    #[test]
    fn abort_leaves_workspace_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = prepare_workspace(root, "ws", None).unwrap();
        std::fs::write(dir.join("marker"), "keep").unwrap();
        let err = prepare_workspace(root, "ws", Some(&|_| WorkspaceChoice::Abort)).unwrap_err();
        assert!(matches!(err, WorkspaceError::Aborted(_)), "{err}");
        assert!(dir.join("marker").exists());
    }

    #[test]
    fn rejects_path_traversal_names() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(prepare_workspace(tmp.path(), "../escape", None).is_err());
        assert!(prepare_workspace(tmp.path(), "a/b", None).is_err());
    }
}
