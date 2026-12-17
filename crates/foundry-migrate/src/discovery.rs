//! §6.1 — codebase discovery & file classification.
//!
//! Walks the scan root with the `ignore` crate (respecting
//! `.gitignore`, `.ignore`, and a project-local `.foundryignore`),
//! classifies every file into one of the five §6.1 classes, skips
//! binaries, builds the quoted-include graph used for §6.5 header
//! cascade annotation, and records discovery statistics.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use crate::types::FileClass;

/// One discovered, classified file ready for scanning.
#[derive(Debug, Clone)]
pub struct ScannedFile {
    /// Scan-root-relative path (`/` separators).
    pub rel_path: String,
    /// Absolute (canonicalized-root-joined) path for reading errors.
    pub abs_path: PathBuf,
    /// §6.1 file class.
    pub class: FileClass,
    /// Lossy UTF-8 contents.
    pub text: String,
    /// Byte offset of each line start (line 0 first).
    pub line_starts: Vec<u32>,
}

impl ScannedFile {
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// 0-indexed line slice (without trailing newline handling by caller).
    pub fn line(&self, idx0: usize) -> Option<&str> {
        let start = *self.line_starts.get(idx0)? as usize;
        let end = self
            .line_starts
            .get(idx0 + 1)
            .map(|s| *s as usize)
            .unwrap_or(self.text.len());
        Some(&self.text[start..end])
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        (0..self.line_starts.len()).map(|i| self.line(i).unwrap_or(""))
    }
}

/// Discovery statistics for the executive summary (§6.1).
#[derive(Debug, Clone, Default, Serialize)]
pub struct DiscoveryStats {
    /// Files per class, in [`FileClass::ALL`] order.
    pub files_by_class: Vec<(FileClass, u32)>,
    /// Total newline-counted lines across scanned files.
    pub total_lines: u64,
    /// Estimated scan duration from the throughput model below.
    pub estimated_ms: u64,
}

impl DiscoveryStats {
    pub fn count(&self, class: FileClass) -> u32 {
        self.files_by_class
            .iter()
            .find(|(c, _)| *c == class)
            .map(|(_, n)| *n)
            .unwrap_or(0)
    }

    pub fn total_files(&self) -> u32 {
        self.files_by_class.iter().map(|(_, n)| *n).sum()
    }
}

/// Throughput model constant (§6.1): estimated lines scanned per
/// second across both engines on a typical host. Deliberately
/// rough — it only feeds the "estimated scan duration" display.
const ESTIMATED_LINES_PER_SEC: u64 = 400_000;

/// Quoted-include graph (§6.1). Edges only for `#include "..."`
/// directives that resolve to a discovered in-root header.
#[derive(Debug, Clone, Default)]
pub struct IncludeGraph {
    /// includer rel_path → included header rel_paths.
    edges: HashMap<String, HashSet<String>>,
    /// header rel_path → direct includer rel_paths.
    includers: HashMap<String, HashSet<String>>,
}

impl IncludeGraph {
    /// Number of Source-class files that include `header_rel`
    /// directly or transitively (§6.5 cascade count).
    pub fn source_includer_count(
        &self,
        header_rel: &str,
        class_of: &HashMap<String, FileClass>,
    ) -> usize {
        let mut visited: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&str> = vec![header_rel];
        let mut count = 0usize;
        while let Some(current) = stack.pop() {
            if let Some(ins) = self.includers.get(current) {
                for inc in ins {
                    if visited.insert(inc.as_str()) {
                        if class_of.get(inc) == Some(&FileClass::Source) {
                            count += 1;
                        }
                        stack.push(inc.as_str());
                    }
                }
            }
        }
        count
    }

    /// Direct includers (for tests/debugging).
    pub fn direct_includers(&self, header_rel: &str) -> Vec<&str> {
        self.includers
            .get(header_rel)
            .map(|s| s.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

/// Result of the discovery pass.
#[derive(Debug, Clone)]
pub struct Discovery {
    /// Scanned files, sorted by `rel_path`.
    pub files: Vec<ScannedFile>,
    /// Quoted-include graph.
    pub include_graph: IncludeGraph,
    /// Discovery statistics.
    pub stats: DiscoveryStats,
}

/// Discovers and classifies everything under `root`.
///
/// `follow_links` (spec 16.4.5) defaults to `false` at call sites:
/// not following symlinks avoids circular-structure confusion;
/// callers opt in via the CLI `--follow-links` flag.
///
/// Errors only when the root itself is unusable (missing / not a
/// directory); per-file read errors skip that file.
pub fn discover(root: &Path, follow_links: bool) -> Result<Discovery, String> {
    if !root.is_dir() {
        return Err(format!(
            "scan root '{}' does not exist or is not a directory",
            root.display()
        ));
    }
    let root_canon = root
        .canonicalize()
        .map_err(|e| format!("cannot resolve scan root {}: {e}", root.display()))?;

    let walker = ignore::WalkBuilder::new(&root_canon)
        .follow_links(follow_links)
        .hidden(false)
        .require_git(false)
        .add_custom_ignore_filename(".foundryignore")
        .filter_entry(|entry| entry.file_name().to_os_string() != ".git")
        .build();

    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut files: Vec<ScannedFile> = Vec::new();
    for entry in walker {
        let Ok(entry) = entry else {
            continue; // symlink loops and unreadable entries are skipped
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let abs_path = entry.path().to_path_buf();
        // Symlink-once: same canonical file reachable via two paths
        // is scanned once under the first relative path (§6.1).
        let canon = abs_path.canonicalize().unwrap_or_else(|_| abs_path.clone());
        if !seen_files.insert(canon.clone()) {
            continue;
        }
        let Ok(rel) = abs_path.strip_prefix(&root_canon) else {
            continue;
        };
        let rel_path = rel.display().to_string().replace('\\', "/");
        let Ok(bytes) = std::fs::read(&abs_path) else {
            continue;
        };
        if is_binary(&bytes) {
            tracing::debug!(
                path = %abs_path.display(),
                "skipping binary file (heuristic, spec 16.4.5)"
            );
            continue;
        }
        let Some(class) = classify(&rel_path, &bytes) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let line_starts = compute_line_starts(&text);
        files.push(ScannedFile {
            rel_path,
            abs_path,
            class,
            text,
            line_starts,
        });
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

    let include_graph = build_include_graph(&files);
    let stats = compute_stats(&files);
    Ok(Discovery {
        files,
        include_graph,
        stats,
    })
}

fn is_binary(bytes: &[u8]) -> bool {
    // §6.1 + spec 16.4.5 hardening: a NUL byte in the first 512
    // bytes, or more than 10% of those bytes not valid UTF-8,
    // marks the file binary (extension checks alone miss renamed
    // objects/archives in a scan tree).
    let sample = &bytes[..bytes.len().min(512)];
    if sample.is_empty() || sample.contains(&0) {
        return !sample.is_empty();
    }
    let mut invalid: usize = 0;
    let mut rest = sample;
    loop {
        match std::str::from_utf8(rest) {
            Ok(_) => break,
            Err(err) => {
                let bad = err
                    .error_len()
                    .unwrap_or_else(|| rest.len() - err.valid_up_to());
                invalid += bad;
                let next = err.valid_up_to() + bad;
                if next >= rest.len() {
                    break;
                }
                rest = &rest[next..];
            }
        }
    }
    invalid * 10 > sample.len()
}

fn compute_line_starts(text: &str) -> Vec<u32> {
    let mut starts = vec![0u32];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push((i + 1) as u32);
        }
    }
    // A trailing newline would otherwise invent a phantom empty
    // final line; drop the start pointing exactly at EOF.
    if starts.len() > 1 && *starts.last().unwrap() as usize == text.len() {
        starts.pop();
    }
    if text.is_empty() {
        starts.clear();
    }
    starts
}

fn compute_stats(files: &[ScannedFile]) -> DiscoveryStats {
    let mut counts: HashMap<FileClass, u32> = HashMap::new();
    let mut total_lines: u64 = 0;
    for f in files {
        *counts.entry(f.class).or_insert(0) += 1;
        total_lines += f.line_count() as u64;
    }
    let estimated_ms = total_lines * 1000 / ESTIMATED_LINES_PER_SEC.max(1);
    DiscoveryStats {
        files_by_class: FileClass::ALL
            .iter()
            .map(|c| (*c, counts.get(c).copied().unwrap_or(0)))
            .collect(),
        total_lines,
        estimated_ms,
    }
}

/// §6.1 classification. Returns `None` for files no engine scans.
fn classify(rel_path: &str, bytes: &[u8]) -> Option<FileClass> {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let ext_lower = ext.to_ascii_lowercase();

    // Build-system files by exact name first.
    if matches!(name, "CMakeLists.txt" | "Makefile" | "meson.build" | "configure.ac")
        || ext_lower == "cmake"
        || ext_lower == "mk"
        || ext_lower == "m4"
    {
        return Some(FileClass::BuildSystem);
    }
    // QNX buildfiles by extension.
    if matches!(ext_lower.as_str(), "buildfile" | "ifs") {
        return Some(FileClass::QnxBuildfile);
    }
    // Source/header extensions (`.C`/`.H` are case-significant).
    if ext == "C" || matches!(ext_lower.as_str(), "c" | "cpp" | "cc" | "cxx") {
        return Some(FileClass::Source);
    }
    if ext == "H" || matches!(ext_lower.as_str(), "h" | "hpp" | "hh") {
        return Some(FileClass::Header);
    }
    // Extensionless/unknown files: QNX buildfile content sniff
    // (`[image]`/`[virtual]` section markers, §6.1).
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let head_lower = head.to_ascii_lowercase();
    if head_lower.contains("[image]") || head_lower.contains("[virtual]") {
        return Some(FileClass::QnxBuildfile);
    }
    match ext_lower.as_str() {
        "sh" | "conf" | "ini" | "yaml" | "yml" => Some(FileClass::Script),
        "json" => {
            // Only QNX-referencing JSON is a script-class file.
            const QNX_KEYS: [&str; 6] = [
                "qnx", "procnto", "io-pkt", "io-sock", "slog", "devnp",
            ];
            if QNX_KEYS.iter().any(|k| head_lower.contains(k)) {
                Some(FileClass::Script)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Lexically normalized include resolution: joins `dir` + quoted
/// path, resolving `.`/`..` textually (no filesystem access).
fn normalize_join(dir_rel: &str, include: &str) -> String {
    let combined = if dir_rel.is_empty() {
        include.to_string()
    } else {
        format!("{dir_rel}/{include}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for comp in combined.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Extracts quoted `#include "..."` targets from one file's lines.
fn quoted_includes(file: &ScannedFile) -> Vec<String> {
    let mut out = Vec::new();
    for line in file.lines() {
        let mut s = line.trim_start();
        if let Some(rest) = s.strip_prefix('#') {
            s = rest.trim_start();
        }
        let Some(rest) = s.strip_prefix("include") else {
            continue;
        };
        let rest = rest.trim_start();
        if let Some(end) = rest.strip_prefix('"').and_then(|r| r.find('"')) {
            out.push(rest[1..1 + end].to_string());
        }
    }
    out
}

fn build_include_graph(files: &[ScannedFile]) -> IncludeGraph {
    let header_set: HashSet<&str> = files
        .iter()
        .filter(|f| f.class == FileClass::Header)
        .map(|f| f.rel_path.as_str())
        .collect();
    let mut graph = IncludeGraph::default();
    for file in files {
        if !matches!(file.class, FileClass::Source | FileClass::Header) {
            continue;
        }
        let dir = file
            .rel_path
            .rsplit_once('/')
            .map(|(d, _)| d)
            .unwrap_or("");
        for inc in quoted_includes(file) {
            let candidate = normalize_join(dir, &inc);
            let resolved = if header_set.contains(candidate.as_str()) {
                Some(candidate)
            } else if header_set.contains(inc.as_str()) {
                Some(inc.clone())
            } else {
                // Unique suffix match against discovered headers.
                let suffix = format!("/{inc}");
                let mut found: Option<&str> = None;
                for h in &header_set {
                    if h.ends_with(&suffix) {
                        if found.is_some() {
                            found = None;
                            break;
                        }
                        found = Some(h);
                    }
                }
                found.map(str::to_string)
            };
            if let Some(target) = resolved {
                graph
                    .edges
                    .entry(file.rel_path.clone())
                    .or_default()
                    .insert(target.clone());
                graph
                    .includers
                    .entry(target)
                    .or_default()
                    .insert(file.rel_path.clone());
            }
        }
    }
    graph
}

/// Component-kind helper kept for the normalization tests.
#[allow(dead_code)]
fn is_parent_component(path: &Path) -> bool {
    path.components().any(|c| c == Component::ParentDir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, rel: &str, contents: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, contents).unwrap();
        p
    }

    fn class_of(disc: &Discovery, rel: &str) -> Option<FileClass> {
        disc.files.iter().find(|f| f.rel_path == rel).map(|f| f.class)
    }

    #[test]
    fn binary_heuristic_nul_and_invalid_utf8_ratio() {
        // Spec 16.4.5: NUL in first 512 bytes → binary.
        assert!(is_binary(b"int main() {}\x00more"));
        // >10% non-UTF-8 in first 512 bytes → binary.
        let mut mostly_junk = vec![0xFFu8; 100];
        mostly_junk.extend_from_slice(b"int main(void){return 0;}\n");
        assert!(is_binary(&mostly_junk));
        // Valid UTF-8 (incl. multibyte) and plain ASCII → text.
        assert!(!is_binary("int main(void){return 0;} // café\n".as_bytes()));
        assert!(!is_binary(b""));
        // Small amount of invalid UTF-8 (<=10%) stays text.
        let mut latin1_comment = b"// caf\xe9\nint x;\n".to_vec();
        latin1_comment.extend(std::iter::repeat(b'a').take(200));
        assert!(!is_binary(&latin1_comment));
    }

    #[test]
    fn binary_content_file_skipped_even_with_source_extension() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "src/real.c", "int main(void){return 0;}\n");
        let fake = tmp.path().join("src/fake.c");
        let mut junk = vec![0xFFu8; 200];
        junk.extend_from_slice(b"int main(void){}\n");
        fs::write(&fake, junk).unwrap();
        let disc = discover(tmp.path(), false).unwrap();
        assert_eq!(class_of(&disc, "src/real.c"), Some(FileClass::Source));
        assert_eq!(class_of(&disc, "src/fake.c"), None);
    }

    #[test]
    fn symlinked_tree_not_followed_by_default() {
        // Spec 16.4.5: follow_links=false (default) must not descend
        // into a symlinked directory; true must. Skipped where the
        // host forbids symlink creation (unprivileged Windows).
        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "linked/outer.c", "int outer(void){return 1;}\n");
        write(tmp.path(), "src/inner.c", "int inner(void){return 0;}\n");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(outside.path(), tmp.path().join("link"));
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(outside.path(), tmp.path().join("link"));
        if linked.is_err() {
            return;
        }
        let disc = discover(tmp.path(), false).unwrap();
        assert!(class_of(&disc, "src/inner.c").is_some());
        assert!(
            disc.files.iter().all(|f| !f.rel_path.contains("link")),
            "no symlinked files by default: {:?}",
            disc.files.iter().map(|f| &f.rel_path).collect::<Vec<_>>()
        );
        let disc = discover(tmp.path(), true).unwrap();
        assert!(
            disc.files.iter().any(|f| f.rel_path.contains("outer.c")),
            "follow_links=true reaches the linked tree"
        );
    }

    #[test]
    fn classifies_all_five_classes() {
        let tmp = tempfile::tempdir().unwrap();
        // git init so .gitignore semantics apply like a real repo.
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(tmp.path())
            .status()
            .unwrap();
        write(tmp.path(), "src/main.c", "int main(void){return 0;}\n");
        write(tmp.path(), "src/main.cpp", "int x;\n");
        write(tmp.path(), "include/lib.h", "#pragma once\n");
        write(tmp.path(), "include/lib.hpp", "#pragma once\n");
        write(tmp.path(), "CMakeLists.txt", "project(demo)\n");
        write(tmp.path(), "cmake/defs.cmake", "# defs\n");
        write(tmp.path(), "Makefile", "all:\n");
        write(tmp.path(), "meson.build", "project('d','c')\n");
        write(tmp.path(), "configure.ac", "AC_INIT\n");
        write(tmp.path(), "image.buildfile", "[image]\n\ttype=ifs\n");
        write(tmp.path(), "startup.ifs", "[virtual=x86_64,shared]\n");
        write(tmp.path(), "images/rawimage", "[image]\n\ttype=ifs\n");
        write(tmp.path(), "scripts/boot.sh", "#!/bin/sh\nio-pkt &\n");
        write(tmp.path(), "conf/system.conf", "x=1\n");
        write(
            tmp.path(),
            "conf/qnx.json",
            "{\"procnto\":\"/boot/sys/procnto-smp-instr\"}\n",
        );
        write(tmp.path(), "conf/plain.json", "{\"name\":\"demo\"}\n");
        write(tmp.path(), "notes.txt", "hello\n");

        let disc = discover(tmp.path(), false).unwrap();
        assert_eq!(class_of(&disc, "src/main.c"), Some(FileClass::Source));
        assert_eq!(class_of(&disc, "src/main.cpp"), Some(FileClass::Source));
        assert_eq!(class_of(&disc, "include/lib.h"), Some(FileClass::Header));
        assert_eq!(class_of(&disc, "include/lib.hpp"), Some(FileClass::Header));
        assert_eq!(class_of(&disc, "CMakeLists.txt"), Some(FileClass::BuildSystem));
        assert_eq!(class_of(&disc, "cmake/defs.cmake"), Some(FileClass::BuildSystem));
        assert_eq!(class_of(&disc, "Makefile"), Some(FileClass::BuildSystem));
        assert_eq!(class_of(&disc, "meson.build"), Some(FileClass::BuildSystem));
        assert_eq!(class_of(&disc, "configure.ac"), Some(FileClass::BuildSystem));
        assert_eq!(class_of(&disc, "image.buildfile"), Some(FileClass::QnxBuildfile));
        assert_eq!(class_of(&disc, "startup.ifs"), Some(FileClass::QnxBuildfile));
        assert_eq!(class_of(&disc, "images/rawimage"), Some(FileClass::QnxBuildfile));
        assert_eq!(class_of(&disc, "scripts/boot.sh"), Some(FileClass::Script));
        assert_eq!(class_of(&disc, "conf/system.conf"), Some(FileClass::Script));
        assert_eq!(class_of(&disc, "conf/qnx.json"), Some(FileClass::Script));
        assert_eq!(class_of(&disc, "conf/plain.json"), None);
        assert_eq!(class_of(&disc, "notes.txt"), None);
        assert_eq!(disc.stats.count(FileClass::Source), 2);
        assert_eq!(disc.stats.count(FileClass::BuildSystem), 5);
        assert!(disc.stats.total_lines >= 10);
    }

    #[test]
    fn respects_gitignore_and_foundryignore_and_skips_binaries() {
        let tmp = tempfile::tempdir().unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(tmp.path())
            .status()
            .unwrap();
        write(tmp.path(), ".gitignore", "ignored/\n");
        write(tmp.path(), ".foundryignore", "vendor/\n");
        write(tmp.path(), "ignored/skip.c", "int a;\n");
        write(tmp.path(), "vendor/skip2.c", "int b;\n");
        write(tmp.path(), "keep/live.c", "int c;\n");
        let bin = tmp.path().join("keep/blob.c");
        let mut bytes = vec![0x7f, b'E', b'L', b'F'];
        bytes.extend([0u8; 16]);
        fs::write(&bin, bytes).unwrap();

        let disc = discover(tmp.path(), false).unwrap();
        assert_eq!(class_of(&disc, "ignored/skip.c"), None);
        assert_eq!(class_of(&disc, "vendor/skip2.c"), None);
        assert_eq!(class_of(&disc, "keep/blob.c"), None, "binary skipped");
        assert_eq!(class_of(&disc, "keep/live.c"), Some(FileClass::Source));
    }

    #[test]
    fn include_graph_transitive_source_count() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#include \"../include/b.h\"\nint main(void){return 0;}\n",
        );
        write(tmp.path(), "src/d.c", "#include \"b.h\"\nint d;\n");
        write(
            tmp.path(),
            "include/b.h",
            "#pragma once\n#include \"c.h\"\nstruct s;\n",
        );
        write(tmp.path(), "include/c.h", "#pragma once\nstruct t;\n");
        write(tmp.path(), "src/sys.c", "#include <sys/slog.h>\nint s;\n");

        let disc = discover(tmp.path(), false).unwrap();
        let class_of: HashMap<String, FileClass> = disc
            .files
            .iter()
            .map(|f| (f.rel_path.clone(), f.class))
            .collect();
        // c.h: included by b.h; b.h includers are sources a.c and d.c.
        assert_eq!(
            disc.include_graph.source_includer_count("include/c.h", &class_of),
            2
        );
        assert_eq!(
            disc.include_graph.source_includer_count("include/b.h", &class_of),
            2
        );
        assert_eq!(
            disc.include_graph.source_includer_count("include/nope.h", &class_of),
            0
        );
        // System includes create no graph edges.
        assert!(disc
            .include_graph
            .direct_includers("sys/slog.h")
            .is_empty());
    }

    #[test]
    fn line_starts_and_lines() {
        let f = ScannedFile {
            rel_path: "x.c".into(),
            abs_path: PathBuf::from("x.c"),
            class: FileClass::Source,
            text: "one\ntwo\nthree".into(),
            line_starts: compute_line_starts("one\ntwo\nthree"),
        };
        assert_eq!(f.line_count(), 3);
        assert_eq!(f.line(1), Some("two\n"));
        assert_eq!(f.line(2), Some("three"));
        assert_eq!(compute_line_starts(""), Vec::<u32>::new());
        assert_eq!(compute_line_starts("a\n").len(), 1);
    }

    #[test]
    fn normalize_join_resolves_dotdot() {
        assert_eq!(normalize_join("src", "../include/b.h"), "include/b.h");
        assert_eq!(normalize_join("", "a/./b.h"), "a/b.h");
        assert_eq!(normalize_join("src/deep", "../../h.h"), "h.h");
    }

    #[test]
    fn missing_root_errors() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(discover(&tmp.path().join("nope"), false).is_err());
        let file = write(tmp.path(), "f.c", "int x;\n");
        assert!(discover(&file, false).is_err(), "a file is not a scan root");
    }
}
