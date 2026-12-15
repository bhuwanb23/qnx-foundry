//! Shared QNX SDP version detection.
//!
//! One reader for both `doctor` (check 7) and `scaffold` (context
//! `qnx_sdp_version`), so the two never disagree about which SDP is
//! installed. Moved here verbatim from `doctor/checks/sdp.rs`.

use std::path::{Path, PathBuf};

/// Finds the SDP version file and returns its root and version.
///
/// The spec puts the file in the SDP root, two levels above
/// `QNX_HOST` (and symmetrically above `QNX_TARGET`). Some Windows
/// installs place it one level up, or in the host or target root
/// itself, so every candidate root is probed; the first directory
/// that holds a version file wins.
pub fn find_sdp_version(
    host_dir: Option<&Path>,
    target_dir: Option<&Path>,
) -> Option<(PathBuf, String)> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |path: Option<PathBuf>| {
        if let Some(p) = path {
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    };
    for base in [host_dir, target_dir].into_iter().flatten() {
        push(
            base.parent()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf),
        );
        push(base.parent().map(Path::to_path_buf));
        push(Some(base.to_path_buf()));
    }
    for root in roots {
        if let Some(version) = read_sdp_version(&root) {
            return Some((root, version));
        }
    }
    None
}

/// Detected SDP version string, for example `8.0.1`, if any.
pub fn detect_sdp_version(host_dir: Option<&Path>, target_dir: Option<&Path>) -> Option<String> {
    find_sdp_version(host_dir, target_dir).map(|(_, version)| version)
}

/// Reads the first `version*` file in the SDP root.
pub fn read_sdp_version(root: &Path) -> Option<String> {
    let names = ["version.xml", "version.info", "version.txt", ".version"];
    for name in names {
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            if let Some(version) = first_version(&text) {
                return Some(version);
            }
        }
    }
    None
}

/// Spec 2.4.2: major version 8 and minor version 0.
pub fn is_sdp_8(version: &str) -> bool {
    let mut parts = version.split('.');
    parts.next() == Some("8") && parts.next() == Some("0")
}

fn first_version(text: &str) -> Option<String> {
    // An XML declaration starts with version="1.0"; that is the XML
    // version, not the SDP version. Remove it before we scan.
    let text = strip_xml_declaration(text);
    if let Some(version) = marked_version(text) {
        return Some(version);
    }
    text.split(|c: char| c == '"' || c == '\'' || c.is_whitespace() || c == '>' || c == '<')
        .map(str::trim)
        .find(|token| is_version_token(token))
        .map(str::to_string)
}

/// Removes a leading `<?xml ... ?>` declaration, if present.
fn strip_xml_declaration(text: &str) -> &str {
    let trimmed = text.trim_start();
    if trimmed.starts_with("<?xml") {
        if let Some(end) = trimmed.find(" ?>").or_else(|| trimmed.find("? >")) {
            return &trimmed[end + 3..];
        }
        if let Some(end) = trimmed.find("?>") {
            return &trimmed[end + 2..];
        }
    }
    text
}

/// Reads a version that sits next to an explicit `version` marker:
/// `<version>8.0.1</version>`, `version="8.0.1"`, `version: 8.0.1`.
fn marked_version(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for marker in ["<version>", "version=", "version:", "version "] {
        if let Some(pos) = lower.find(marker) {
            let rest = &text[pos + marker.len()..];
            let token: String = rest
                .trim_start_matches(['"', '\'', ' ', '\t'])
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let token = token.trim_end_matches('.');
            if is_version_token(token) {
                return Some(token.to_string());
            }
        }
    }
    None
}

/// A token such as `8`, `8.0` or `8.0.1`: digit groups, short.
fn is_version_token(token: &str) -> bool {
    let mut parts = token.split('.');
    let major = parts.next().unwrap_or("");
    let minor = parts.next().unwrap_or("");
    !major.is_empty()
        && major.chars().all(|c| c.is_ascii_digit())
        && !minor.is_empty()
        && minor.chars().all(|c| c.is_ascii_digit())
        && token.len() <= 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_marked_and_plain_versions() {
        assert_eq!(read_sdp_version(Path::new("/definitely/missing")), None);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("version.txt"), "version: 8.0.1\n").unwrap();
        assert_eq!(read_sdp_version(dir.path()).as_deref(), Some("8.0.1"));
        std::fs::write(dir.path().join("version.txt"), "plain 7.1 text\n").unwrap();
        assert_eq!(read_sdp_version(dir.path()).as_deref(), Some("7.1"));
    }

    #[test]
    fn xml_declaration_version_is_not_sdp_version() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("version.xml"),
            "<?xml version=\"1.0\"?><sdp><version>8.0.2</version></sdp>",
        )
        .unwrap();
        assert_eq!(read_sdp_version(dir.path()).as_deref(), Some("8.0.2"));
        assert!(is_sdp_8("8.0.2"));
        assert!(!is_sdp_8("8.1.0"));
        assert!(!is_sdp_8("7.0.1"));
    }

    #[test]
    fn finds_version_two_levels_above_host() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("version.info"), "8.0.0").unwrap();
        let host = root.path().join("host").join("linux-x86_64");
        let found = find_sdp_version(Some(&host), None).unwrap();
        assert_eq!(found.0, root.path());
        assert_eq!(found.1, "8.0.0");
        assert_eq!(
            detect_sdp_version(Some(&host), None).as_deref(),
            Some("8.0.0")
        );
        assert_eq!(detect_sdp_version(None, None), None);
    }
}
