//! Stage 1 input validation (§5.3.1): repository URL and flag rules.
//!
//! Runs before anything network-related or time-consuming. The URL
//! parser is hand-rolled for the two shapes git accepts here —
//! `https://…` and `git@host:…` — because the workspace name and the
//! `owner/repo` shape check are exactly the parts a generic URL
//! parser would not give us. Hosts with known patterns (GitHub,
//! GitLab, Bitbucket) get the strict `owner/repo` shape, which is
//! what rejects raw-file and web-page URLs; other hosts are accepted
//! generically with the repository name taken from the last segment.

use std::fmt;

use crate::state::PortOptions;

/// Which hosting service a repository URL belongs to (§5.3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    /// `github.com`
    GitHub,
    /// `gitlab.com`
    GitLab,
    /// `bitbucket.org`
    Bitbucket,
    /// Any other host; accepted with generic shape rules.
    Generic,
    /// A local filesystem path (`--local`, spec 16.4.4); there is
    /// no host — identity derives from the directory name.
    Local,
}

impl HostKind {
    /// Classifies a (lowercased) host name.
    fn of(host: &str) -> Self {
        match host {
            "github.com" => HostKind::GitHub,
            "gitlab.com" => HostKind::GitLab,
            "bitbucket.org" => HostKind::Bitbucket,
            _ => HostKind::Generic,
        }
    }

    /// Short label for messages and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            HostKind::GitHub => "GitHub",
            HostKind::GitLab => "GitLab",
            HostKind::Bitbucket => "Bitbucket",
            HostKind::Generic => "generic host",
            HostKind::Local => "local path",
        }
    }
}

/// A parsed, validated repository reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    /// Lowercased host name.
    pub host: String,
    /// Which service the host belongs to.
    pub host_kind: HostKind,
    /// Owner (user, org, or — on GitLab — nested group path).
    /// Empty for generic single-segment URLs.
    pub owner: String,
    /// Repository name with any `.git` suffix stripped; doubles as
    /// the workspace directory prefix (§5.3.2).
    pub name: String,
    /// Normalized `https://host/owner/name` form used for the
    /// workspace URL hash (§5.3.2), so `git@…:` and `https://…`
    /// spellings of the same repository share one workspace.
    pub canonical_url: String,
}

/// Why Stage 1 validation failed. Messages are written for the
/// person who typed the command line, not for a log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    /// The URL string was empty or whitespace.
    Empty,
    /// The URL does not have a recognized git shape.
    Malformed(String),
    /// The scheme is not `https://` or `git@`.
    UnsupportedScheme(String),
    /// A known host's URL is not in `owner/repo` clone form
    /// (e.g. a web page or raw-file URL).
    NotCloneUrl {
        /// Host kind that imposed the shape.
        host_kind: HostKind,
        /// Host name, for the message.
        host: String,
    },
    /// `--max-iterations` outside 1..=50.
    InvalidIterations(u32),
    /// Two flags that cannot be combined were both given.
    FlagConflict(String),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationError::Empty => write!(f, "no repository URL was given"),
            ValidationError::Malformed(why) => write!(f, "invalid repository URL: {why}"),
            ValidationError::UnsupportedScheme(scheme) => write!(
                f,
                "unsupported URL scheme '{scheme}'; use an https:// or git@…: clone URL"
            ),
            ValidationError::NotCloneUrl { host_kind, host } => write!(
                f,
                "this {} URL is not in clone form; expected https://{host}/<owner>/<repo> \
                 (web-page and raw-file URLs cannot be ported)",
                host_kind.as_str()
            ),
            ValidationError::InvalidIterations(n) => write!(
                f,
                "--max-iterations {n} is out of range; use a value between 1 and 50"
            ),
            ValidationError::FlagConflict(why) => write!(f, "conflicting flags: {why}"),
        }
    }
}

impl std::error::Error for ValidationError {}

/// Parses and validates a repository URL (§5.3.1).
pub fn parse_repo_url(url: &str) -> Result<RepoRef, ValidationError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(ValidationError::Empty);
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ValidationError::Malformed(
            "the URL contains whitespace or control characters".into(),
        ));
    }

    // Split into (host, path) for the two accepted shapes.
    let (host_raw, path_raw) = if let Some(rest) = url.strip_prefix("https://") {
        rest.split_once('/')
            .ok_or_else(|| ValidationError::Malformed("missing '/<owner>/<repo>' path".into()))?
    } else if let Some(rest) = url.strip_prefix("git@") {
        rest.split_once(':').ok_or_else(|| {
            ValidationError::Malformed("expected git@<host>:<owner>/<repo>".into())
        })?
    } else {
        let scheme = url
            .split_once("://")
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| "(none)".into());
        return Err(ValidationError::UnsupportedScheme(scheme));
    };

    // Host: no userinfo, no port — clone URLs for the supported
    // hosts never carry either, and accepting them would change the
    // workspace identity silently.
    if host_raw.contains('@') || host_raw.contains(':') {
        return Err(ValidationError::Malformed(
            "userinfo and ports are not supported in clone URLs".into(),
        ));
    }
    let host = host_raw.to_ascii_lowercase();
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(ValidationError::Malformed(format!(
            "'{host_raw}' is not a valid host name"
        )));
    }
    let host_kind = HostKind::of(&host);

    // Path segments, `.git` suffix stripped from the repository name.
    let mut segments: Vec<&str> = path_raw.split('/').filter(|s| !s.is_empty()).collect();
    let last = segments.last_mut().ok_or_else(|| {
        ValidationError::Malformed("missing '/<owner>/<repo>' path".into())
    })?;
    if let Some(stripped) = last.strip_suffix(".git") {
        *last = stripped;
    }
    let name = segments.last().copied().unwrap_or_default();
    if !valid_repo_name(name) {
        return Err(ValidationError::Malformed(format!(
            "'{name}' is not a valid repository name"
        )));
    }

    // Shape rules per host kind.
    let owner = match host_kind {
        // GitHub/Bitbucket clone URLs are exactly owner/repo; extra
        // segments mean a web-page URL (…/tree/…, …/blob/…).
        HostKind::GitHub | HostKind::Bitbucket => {
            if segments.len() != 2 {
                return Err(ValidationError::NotCloneUrl { host_kind, host });
            }
            segments[0].to_string()
        }
        // GitLab allows nested groups: group/subgroup/repo.
        HostKind::GitLab => {
            if segments.len() < 2 {
                return Err(ValidationError::NotCloneUrl { host_kind, host });
            }
            segments[..segments.len() - 1].join("/")
        }
        // Generic hosts: repo is the last segment, owner may be a
        // path prefix or absent entirely.
        HostKind::Generic => segments[..segments.len() - 1].join("/"),
        // HostKind::of never yields Local (local refs are built by
        // repo_ref_for_local_path); no owner exists for a path.
        HostKind::Local => String::new(),
    };

    let mut canonical = format!("https://{host}");
    for seg in &segments {
        canonical.push('/');
        canonical.push_str(seg);
    }

    Ok(RepoRef {
        host,
        host_kind,
        owner,
        name: name.to_string(),
        canonical_url: canonical,
    })
}

/// Builds a [`RepoRef`] for a local filesystem source (spec
/// 16.4.4 `--local`): the path must be an existing directory; the
/// repository name (workspace prefix) is the directory's final
/// component, and the canonical identity is the path itself.
pub fn repo_ref_for_local_path(path: &str) -> Result<RepoRef, ValidationError> {
    let path = path.trim();
    let dir = std::path::Path::new(path);
    if !dir.is_dir() {
        return Err(ValidationError::Malformed(format!(
            "local path '{path}' is not an existing directory"
        )));
    }
    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = name.strip_suffix(".git").unwrap_or(&name).to_string();
    if !valid_repo_name(&name) {
        return Err(ValidationError::Malformed(format!(
            "directory name '{name}' cannot be used as a workspace name; \
             rename the directory to letters, digits, '-', '_' or '.'"
        )));
    }
    Ok(RepoRef {
        host: String::new(),
        host_kind: HostKind::Local,
        owner: String::new(),
        name,
        canonical_url: path.to_string(),
    })
}

fn valid_repo_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Validates the flag combination (§5.3.1): iteration bound and the
/// `--no-qemu` / `--smoke-test` conflict. The fix strategy is an
/// enum, so "patch or shim, not both/neither" is enforced by clap
/// and the config parser before this point.
pub fn validate_options(options: &PortOptions) -> Result<(), ValidationError> {
    if !(1..=50).contains(&options.max_iterations) {
        return Err(ValidationError::InvalidIterations(options.max_iterations));
    }
    if options.no_qemu && options.smoke_test {
        return Err(ValidationError::FlagConflict(
            "--smoke-test needs QEMU deployment; drop --no-qemu or --smoke-test".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::FixStrategy;

    #[test]
    fn parses_all_supported_shapes() {
        let cases = [
            ("https://github.com/gabime/spdlog", "github.com", "gabime", "spdlog"),
            ("https://github.com/gabime/spdlog.git", "github.com", "gabime", "spdlog"),
            ("https://github.com/gabime/spdlog/", "github.com", "gabime", "spdlog"),
            ("git@github.com:gabime/spdlog.git", "github.com", "gabime", "spdlog"),
            ("https://gitlab.com/group/sub/repo", "gitlab.com", "group/sub", "repo"),
            ("git@gitlab.com:group/repo.git", "gitlab.com", "group", "repo"),
            ("https://bitbucket.org/team/lib", "bitbucket.org", "team", "lib"),
            ("https://codeberg.org/user/repo", "codeberg.org", "user", "repo"),
            ("https://git.example.com/repo.git", "git.example.com", "", "repo"),
        ];
        for (url, host, owner, name) in cases {
            let repo = parse_repo_url(url).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert_eq!(repo.host, host, "{url}");
            assert_eq!(repo.owner, owner, "{url}");
            assert_eq!(repo.name, name, "{url}");
        }
    }

    #[test]
    fn canonical_url_unifies_https_and_ssh_spellings() {
        let https = parse_repo_url("https://github.com/gabime/spdlog.git").unwrap();
        let ssh = parse_repo_url("git@github.com:gabime/spdlog").unwrap();
        assert_eq!(https.canonical_url, ssh.canonical_url);
        assert_eq!(https.canonical_url, "https://github.com/gabime/spdlog");
    }

    #[test]
    fn host_kind_classification() {
        assert_eq!(HostKind::of("github.com"), HostKind::GitHub);
        assert_eq!(HostKind::of("gitlab.com"), HostKind::GitLab);
        assert_eq!(HostKind::of("bitbucket.org"), HostKind::Bitbucket);
        assert_eq!(HostKind::of("example.com"), HostKind::Generic);
    }

    #[test]
    fn rejects_bad_urls() {
        for url in [
            "",
            "   ",
            "not-a-url",
            "github.com/gabime/spdlog",
            "http://github.com/gabime/spdlog",
            "ftp://github.com/gabime/spdlog",
            "file:///tmp/spdlog",
            "https://github.com",
            "https://github.com/",
            "https://github.com/gabime",
            "https://github.com/gabime/spdlog/tree/main",
            "https://github.com/gabime/spdlog/blob/main/README.md",
            "git@github.com:gabime",
            "https://git@github.com/gabime/spdlog",
            "https://github.com:443/gabime/spdlog",
            "https://github.com/gabime/bad name",
            "https://github.com/gabime/..",
            "https://github.com/gabime/.git",
        ] {
            assert!(parse_repo_url(url).is_err(), "should reject: {url:?}");
        }
    }

    #[test]
    fn error_messages_are_specific() {
        let err = parse_repo_url("http://github.com/a/b").unwrap_err();
        assert!(err.to_string().contains("http"), "{err}");
        let err = parse_repo_url("https://github.com/a/b/tree/x").unwrap_err();
        assert!(err.to_string().contains("clone form"), "{err}");
        let err = parse_repo_url("").unwrap_err();
        assert!(err.to_string().contains("no repository URL"), "{err}");
    }

    #[test]
    fn iteration_bounds() {
        for (n, ok) in [(0, false), (1, true), (10, true), (50, true), (51, false), (999, false)] {
            let mut opts = PortOptions::new("https://github.com/a/b");
            opts.max_iterations = n;
            assert_eq!(validate_options(&opts).is_ok(), ok, "n={n}");
        }
    }

    #[test]
    fn qemu_smoke_conflict() {
        let mut opts = PortOptions::new("https://github.com/a/b");
        opts.no_qemu = true;
        opts.smoke_test = true;
        let err = validate_options(&opts).unwrap_err();
        assert!(err.to_string().contains("--smoke-test"), "{err}");

        opts.smoke_test = false;
        assert!(validate_options(&opts).is_ok());
        opts.no_qemu = false;
        opts.smoke_test = true;
        assert!(validate_options(&opts).is_ok());
    }

    #[test]
    fn fix_strategy_round_trips() {
        assert_eq!(FixStrategy::Patch.to_string(), "patch");
        assert_eq!(FixStrategy::Shim.to_string(), "shim");
    }

    #[test]
    fn local_path_repo_ref_derives_from_directory() {
        // Spec 16.4.4 --local.
        let tmp = tempfile::tempdir().unwrap();
        let repo_dir = tmp.path().join("my-lib");
        std::fs::create_dir(&repo_dir).unwrap();
        let repo = repo_ref_for_local_path(repo_dir.to_str().unwrap()).unwrap();
        assert_eq!(repo.name, "my-lib");
        assert_eq!(repo.host_kind, HostKind::Local);
        assert_eq!(repo.host_kind.as_str(), "local path");
        assert_eq!(repo.canonical_url, repo_dir.to_str().unwrap());
        // Missing path and file-as-path are rejected.
        assert!(repo_ref_for_local_path(tmp.path().join("nope").to_str().unwrap()).is_err());
        let file = tmp.path().join("afile");
        std::fs::write(&file, b"x").unwrap();
        assert!(repo_ref_for_local_path(file.to_str().unwrap()).is_err());
        // A `.git`-suffixed directory name strips like a URL name.
        let git_dir = tmp.path().join("other.git");
        std::fs::create_dir(&git_dir).unwrap();
        assert_eq!(
            repo_ref_for_local_path(git_dir.to_str().unwrap()).unwrap().name,
            "other"
        );
    }
}
