//! Platform-appropriate directories and program lookup.
//!
//! All directories are injectable so tests can point at a temporary
//! directory instead of the real home directory.

use std::path::{Path, PathBuf};

/// Application directory name used under the platform config/data roots.
pub const APP_DIR: &str = "qnx-foundry";

/// Config, data, and report locations for one installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Directory that holds `config.toml`.
    pub config_dir: PathBuf,
    /// Directory that holds QEMU instance state files.
    pub data_dir: PathBuf,
}

impl Paths {
    /// Paths under an explicit root. Used by tests and by `--data-root`.
    pub fn rooted(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config_dir: root.join(APP_DIR),
            data_dir: root.join(APP_DIR).join("state"),
        }
    }

    /// Real paths for this user.
    ///
    /// Uses `~/.config` on Linux, `~/Library/Application Support` on macOS,
    /// `%APPDATA%` on Windows. Falls back to the current directory only if
    /// the platform has no home directory (very unusual).
    pub fn platform() -> Self {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        let data = dirs::data_dir().unwrap_or_else(|| base.clone());
        Self {
            config_dir: base.join(APP_DIR),
            data_dir: data.join(APP_DIR),
        }
    }

    /// Full path to `config.toml`.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// Directory that holds one JSON file per QEMU instance.
    pub fn instances_dir(&self) -> PathBuf {
        self.data_dir.join("instances")
    }

    /// Directory used for temporary clone workspaces.
    pub fn workspaces_dir(&self) -> PathBuf {
        self.data_dir.join("workspaces")
    }

    /// Cross-run rule effectiveness store file (§5.15.2).
    pub fn rule_stats_path(&self) -> PathBuf {
        self.data_dir.join("rule-stats.json")
    }
}

/// Finds a program on `PATH`, adding `.exe` on Windows.
///
/// Returns `None` when the program is absent. Callers turn that into an
/// error that names the setting or package to install.
pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }

    let path_var = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string())
            .split(';')
            .map(|s| s.to_ascii_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };

    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let mut name = program.to_string();
            name.push_str(ext);
            let full = dir.join(&name);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Returns the user's home directory, or `None` if the platform has none.
pub fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooted_paths_nest_under_one_root() {
        let paths = Paths::rooted("/tmp/example");
        assert!(paths.config_file().ends_with("config.toml"));
        assert!(paths.instances_dir().ends_with("instances"));
        assert!(paths.config_dir.starts_with("/tmp/example"));
    }

    #[test]
    fn platform_paths_end_with_app_dir() {
        let paths = Paths::platform();
        assert!(paths.config_dir.to_string_lossy().contains(APP_DIR));
    }

    #[test]
    fn find_in_path_misses_impossible_program() {
        assert!(find_in_path("foundry-no-such-program-xyz").is_none());
    }

    #[test]
    fn find_in_path_resolves_absolute_file() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let file = tmp.path().join("tool");
        std::fs::write(&file, b"#!").expect("write");
        assert_eq!(find_in_path(file.to_str().unwrap()), Some(file));
    }
}
