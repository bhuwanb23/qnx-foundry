//! Stage 3 — build system detection (§5.5).
//!
//! Existence checks alone are not enough (§5.5.1): a project can carry
//! a `CMakeLists.txt`, a `Makefile`, and a `configure.ac` at once, and
//! the detector must pick the one to port with and say how sure it
//! is. Each candidate earns a confidence score (§5.5.3); the highest
//! wins, ties break by the §5.5.2 priority order (CMake > Meson >
//! Autotools > Make > Direct). Candidates scoring above 70% are
//! reported as alternatives. Nested build systems (§5.5.4) are
//! noted, never selected — the top-level system is authoritative.
//!
//! For CMake projects the root `CMakeLists.txt` gets a deep analysis
//! (§5.5.5): version requirement and line-numbered problematic
//! patterns that Stage 4 turns into toolchain shims and iteration-0
//! fixes.

use std::path::{Path, PathBuf};

use foundry_core::buildsys::BuildSystem;
use regex::Regex;
use serde::{Deserialize, Serialize};

/// One detected build system and how confident the detector is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedBuildSystem {
    /// Which system.
    pub system: BuildSystem,
    /// Confidence 0–100 (§5.5.3).
    pub confidence: u8,
    /// Entry-point file, relative to the repository root.
    pub entry_point: PathBuf,
    /// Detector notes (risk warnings, source lists, …).
    pub notes: Vec<String>,
    /// Top-level C/C++ sources; only populated for `Direct`.
    pub sources: Vec<PathBuf>,
}

/// A build system found below the root (§5.5.4). Reported for the
/// verbose log; never handled automatically in this stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NestedBuildSystem {
    /// Directory (relative to root) holding the build files.
    pub path: PathBuf,
    /// Which system lives there.
    pub system: BuildSystem,
}

/// A problematic pattern found in `CMakeLists.txt` (§5.5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmakeIssueKind {
    /// `find_package(Threads …)` — QNX threads live in libc.
    FindPackageThreads,
    /// `-lpthread` in a link line.
    PthreadLink,
    /// `-lrt` in a link line.
    RtLink,
    /// `-ldl` in a link line.
    DlLink,
    /// `__linux__` (or `-D__linux`) defined for the build.
    LinuxDefine,
    /// `if(UNIX)` block — may need an `OR QNX` variant.
    UnixBlock,
    /// `if(LINUX)` block — needs an explicit QNX path.
    LinuxBlock,
    /// Hardcoded `/proc/…` path — does not exist on QNX.
    ProcPath,
    /// `find_library(… epoll …)` — epoll is not a library.
    EpollLibrary,
}

impl CmakeIssueKind {
    /// Short label for reports, e.g. `-lpthread`.
    pub fn as_str(self) -> &'static str {
        match self {
            CmakeIssueKind::FindPackageThreads => "find_package(Threads)",
            CmakeIssueKind::PthreadLink => "-lpthread",
            CmakeIssueKind::RtLink => "-lrt",
            CmakeIssueKind::DlLink => "-ldl",
            CmakeIssueKind::LinuxDefine => "__linux__ define",
            CmakeIssueKind::UnixBlock => "if(UNIX)",
            CmakeIssueKind::LinuxBlock => "if(LINUX)",
            CmakeIssueKind::ProcPath => "/proc/ path",
            CmakeIssueKind::EpollLibrary => "find_library(epoll)",
        }
    }
}

/// One line-numbered finding from the CMake deep analysis (§5.5.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CmakeIssue {
    /// What was found.
    pub kind: CmakeIssueKind,
    /// One-based line number in `CMakeLists.txt`.
    pub line: u32,
    /// The offending line, trimmed.
    pub text: String,
}

/// Result of scanning the root `CMakeLists.txt` (§5.5.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CmakeAnalysis {
    /// `cmake_minimum_required(VERSION …)` as written, if present.
    pub min_version: Option<String>,
    /// Parsed (major, minor); QNX support needs 3.21+ (§5.5.5).
    pub needs_version_bump: bool,
    /// Line-numbered problematic patterns.
    pub issues: Vec<CmakeIssue>,
}

/// The Stage 3 report (§5.5.6), stored in [`crate::state::PortState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectionReport {
    /// The build system the pipeline will use.
    pub primary: DetectedBuildSystem,
    /// Other candidates scoring above 70% (§5.5.3).
    pub alternatives: Vec<DetectedBuildSystem>,
    /// Build systems in subdirectories (depth ≤ 2, §5.5.4).
    pub nested: Vec<NestedBuildSystem>,
    /// Deep analysis when the root has a `CMakeLists.txt`.
    pub cmake_analysis: Option<CmakeAnalysis>,
    /// No compiled targets with sources — header-only library (§5.17.1).
    #[serde(default)]
    pub header_only: bool,
    /// Main public header for the compile-check program (§5.17.1),
    /// repo-relative, when one was identified.
    #[serde(default)]
    pub main_header: Option<String>,
    /// Files already mentioning QNX support (§5.17.3), capped at 10.
    #[serde(default)]
    pub existing_qnx_files: Vec<String>,
}

impl DetectionReport {
    /// The primary build system (what `buildsys::plan` consumes).
    pub fn system(&self) -> BuildSystem {
        self.primary.system
    }

    /// Applies a user `--build-system` override (spec 16.4.1):
    /// replaces the primary system and recomputes the header-only
    /// classification for the forced system, keeping the detected
    /// alternatives for reporting.
    pub fn with_system_override(mut self, root: &Path, system: BuildSystem) -> Self {
        self.primary.system = system;
        let (header_only, main_header) = classify_header_only(root, &self.primary);
        self.header_only = header_only;
        self.main_header = main_header;
        self
    }

    /// Every detected root build system (spec 16.4.1 multi-system
    /// reporting): primary first, then alternatives scoring above
    /// threshold, deduplicated, as lowercase labels.
    pub fn all_systems(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![self.primary.system.as_str().to_string()];
        for alt in &self.alternatives {
            let label = alt.system.as_str().to_string();
            if !out.contains(&label) {
                out.push(label);
            }
        }
        out
    }

    /// Renders the §5.5.6 report block for the progress display.
    pub fn render(&self) -> String {
        let mut out = String::from("Build System Detection:\n");
        let p = &self.primary;
        out.push_str(&format!(
            "  ✓ {} detected (confidence: {}%)\n",
            display_name(p.system),
            p.confidence
        ));
        out.push_str(&format!(
            "     Entry point: {}\n",
            p.entry_point.display()
        ));
        if let Some(analysis) = &self.cmake_analysis {
            if let Some(version) = &analysis.min_version {
                if analysis.needs_version_bump {
                    out.push_str(&format!(
                        "     CMake version requirement: {version} (QNX needs 3.21+)\n"
                    ));
                } else {
                    out.push_str(&format!(
                        "     CMake version requirement: {version}\n"
                    ));
                }
            }
            if !analysis.issues.is_empty() {
                let mut kinds: Vec<&'static str> = Vec::new();
                for issue in &analysis.issues {
                    let label = issue.kind.as_str();
                    if !kinds.contains(&label) {
                        kinds.push(label);
                    }
                }
                out.push_str(&format!(
                    "     Detected problematic patterns: {}\n",
                    kinds.join(", ")
                ));
            }
        }
        if !self.nested.is_empty() {
            out.push_str(&format!(
                "     Nested build systems: {} (not handled automatically)\n",
                self.nested.len()
            ));
        }
        for note in &p.notes {
            out.push_str(&format!("     Note: {note}\n"));
        }
        for alt in &self.alternatives {
            out.push_str(&format!(
                "  ℹ {} also present (confidence: {}%) — will not be used\n",
                display_name(alt.system),
                alt.confidence
            ));
        }
        out.trim_end().to_string()
    }
}

/// Display name for reports (`CMake`, `Meson`, …).
fn display_name(system: BuildSystem) -> &'static str {
    match system {
        BuildSystem::Cmake => "CMake",
        BuildSystem::Meson => "Meson",
        BuildSystem::Autotools => "Autotools",
        BuildSystem::Make => "Make",
        BuildSystem::Direct => "Direct qcc",
    }
}

/// §5.5.2 priority rank (lower wins ties).
fn priority(system: BuildSystem) -> u8 {
    match system {
        BuildSystem::Cmake => 0,
        BuildSystem::Meson => 1,
        BuildSystem::Autotools => 2,
        BuildSystem::Make => 3,
        BuildSystem::Direct => 4,
    }
}

/// Runs the full Stage 3 detection over a cloned repository (§5.5).
pub fn detect_build_systems(root: &Path) -> DetectionReport {
    let has = |name: &str| root.join(name).is_file();
    let cmake_present = has("CMakeLists.txt");
    let meson_present = has("meson.build");
    let autotools_present = has("configure.ac") || has("configure.in") || has("configure");
    let make_present = has("Makefile") || has("makefile") || has("GNUmakefile");
    let competitors = [cmake_present, meson_present, autotools_present, make_present]
        .iter()
        .filter(|p| **p)
        .count();
    // "Absence of competing build system files" bonus (§5.5.3).
    let lonely = |present: bool| u8::from(present && competitors == 1) * 10;

    let mut candidates: Vec<DetectedBuildSystem> = Vec::new();

    if cmake_present {
        let text = read_lossy(&root.join("CMakeLists.txt"));
        let mut score: u16 = 40;
        if root.join("cmake").is_dir() {
            score += 20;
        }
        if has("CMakePresets.json") {
            score += 10;
        }
        if text.contains("project(") {
            score += 15;
        }
        if text.contains("add_executable(") || text.contains("add_library(") {
            score += 15;
        }
        score += u16::from(lonely(true));
        candidates.push(DetectedBuildSystem {
            system: BuildSystem::Cmake,
            confidence: score.min(100) as u8,
            entry_point: PathBuf::from("CMakeLists.txt"),
            notes: Vec::new(),
            sources: Vec::new(),
        });
    }

    if meson_present {
        let text = read_lossy(&root.join("meson.build"));
        let mut score: u16 = 55;
        if text.contains("project(") {
            score += 20;
        }
        if text.contains("subdir(") {
            score += 10;
        }
        score += u16::from(lonely(true));
        candidates.push(DetectedBuildSystem {
            system: BuildSystem::Meson,
            confidence: score.min(100) as u8,
            entry_point: PathBuf::from("meson.build"),
            notes: Vec::new(),
            sources: Vec::new(),
        });
    }

    if autotools_present {
        let mut score: u16 = 30;
        let mut entry = "configure";
        if has("configure.ac") {
            score = 50;
            entry = "configure.ac";
        } else if has("configure.in") {
            score = 40;
            entry = "configure.in";
        }
        if has("Makefile.am") {
            score += 10;
        }
        if has("aclocal.m4") {
            score += 10;
        }
        score += u16::from(lonely(true));
        candidates.push(DetectedBuildSystem {
            system: BuildSystem::Autotools,
            confidence: score.min(100) as u8,
            entry_point: PathBuf::from(entry),
            notes: Vec::new(),
            sources: Vec::new(),
        });
    }

    if make_present {
        let entry = if has("Makefile") {
            "Makefile"
        } else if has("GNUmakefile") {
            "GNUmakefile"
        } else {
            "makefile"
        };
        let text = read_lossy(&root.join(entry));
        let mut score: u16 = 50;
        if text.contains("include ") && text.contains(".mk") {
            score += 10;
        }
        if text.contains("$(CC)") || text.contains("${CC}") {
            score += 10;
        }
        score += u16::from(lonely(true));
        let mut notes = make_risk_notes(&text);
        if notes.is_empty() {
            notes.push("uses $(CC); toolchain injection via environment".into());
        }
        candidates.push(DetectedBuildSystem {
            system: BuildSystem::Make,
            confidence: score.min(100) as u8,
            entry_point: PathBuf::from(entry),
            notes,
            sources: Vec::new(),
        });
    }

    // Priority 5 (§5.5.2): loose C/C++ files at the root.
    let sources = loose_sources(root);
    if !sources.is_empty() {
        let entry = sources[0].clone();
        candidates.push(DetectedBuildSystem {
            system: BuildSystem::Direct,
            confidence: 40,
            entry_point: entry,
            notes: vec![format!(
                "{} loose C/C++ file(s) at the root; compiling directly with qcc",
                sources.len()
            )],
            sources,
        });
    }

    candidates.sort_by(|a, b| {
        b.confidence
            .cmp(&a.confidence)
            .then_with(|| priority(a.system).cmp(&priority(b.system)))
    });
    let mut iter = candidates.into_iter();
    let primary = iter.next().unwrap_or_else(|| DetectedBuildSystem {
        system: BuildSystem::Direct,
        confidence: 0,
        entry_point: PathBuf::new(),
        notes: vec!["no build system or loose C/C++ sources found".into()],
        sources: Vec::new(),
    });
    let alternatives: Vec<DetectedBuildSystem> =
        iter.filter(|c| c.confidence > 70).collect();

    let (header_only, main_header) = classify_header_only(root, &primary);

    DetectionReport {
        primary,
        alternatives,
        nested: scan_nested(root),
        header_only,
        main_header,
        existing_qnx_files: scan_existing_qnx(root),
        cmake_analysis: if cmake_present {
            Some(analyze_cmake_lists(&root.join("CMakeLists.txt")))
        } else {
            None
        },
    }
}

/// Public headers directly under `include/` (repo-relative, sorted).
/// Used by the header-only compile check (§5.17.1).
pub fn public_headers(root: &Path) -> Vec<String> {
    // Recursive under include/ (depth-limited): real header-only
    // libraries nest headers at include/<project>/*.hpp (the
    // nlohmann/json layout), which a flat scan misses — that made
    // the Direct branch of classify_header_only report false for
    // exactly the trees it exists to classify (Phase 16 finding).
    fn walk(dir: &Path, root: &Path, depth: usize, out: &mut Vec<String>) {
        if depth > 3 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                walk(&path, root, depth + 1, out);
            } else if path.is_file() {
                let is_header = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e, "h" | "hh" | "hpp" | "hxx"));
                if is_header {
                    if let Ok(rel) = path.strip_prefix(root) {
                        out.push(rel.display().to_string().replace('\\', "/"));
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("include"), root, 0, &mut out);
    out.sort();
    out
}

fn cmake_has_compiled_targets(text: &str) -> bool {
    // True when any add_executable/add_library command names a
    // compilable source (.c/.cpp/.cc/.cxx/.C) before its close paren.
    let bytes = text.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("add_executable").or_else(|| text[search_from..].find("add_library")) {
        let start = search_from + rel;
        let Some(open) = text[start..].find('(') else {
            break;
        };
        let open = start + open;
        let mut depth = 0i32;
        let mut end = text.len();
        for (i, &b) in bytes.iter().enumerate().skip(open) {
            match b {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &text[open..end];
        for ext in [".cpp", ".cxx", ".cc", ".c", ".C"] {
            if body.contains(ext) {
                return true;
            }
        }
        search_from = end;
    }
    false
}

/// True when any CMakeLists.txt in the tree (depth ≤ 3, skipping
/// build/test/example/docs dirs) declares a compiled target.
/// `tests/` is skipped deliberately: nlohmann/json has hundreds of
/// test .cpp files yet is a genuinely header-only INTERFACE library
/// (§16.1) — test compilations do not make the library compiled.
fn tree_has_compiled_cmake_targets(root: &Path) -> bool {
    fn walk(dir: &Path, depth: u32) -> bool {
        if depth > 3 {
            return false;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_file() && (name == "CMakeLists.txt" || name == "cmakelists.txt") {
                if cmake_has_compiled_targets(&read_lossy(&path)) {
                    return true;
                }
            } else if path.is_dir() {
                let skip = name.starts_with('.')
                    || matches!(
                        name,
                        "build"
                            | "tests"
                            | "test"
                            | "examples"
                            | "example"
                            | "docs"
                            | "CMakeFiles"
                    );
                if !skip && walk(&path, depth + 1) {
                    return true;
                }
            }
        }
        false
    }
    walk(root, 0)
}

/// Header-only classification (§5.17.1): CMake without compiled
/// targets, or a Direct fallback with no loose sources but with
/// public headers.
fn classify_header_only(root: &Path, primary: &DetectedBuildSystem) -> (bool, Option<String>) {
    let headers = public_headers(root);
    let header_only = match primary.system {
        BuildSystem::Cmake => {
            let text = read_lossy(&root.join("CMakeLists.txt"));
            // §16.1 finding (Mosquitto): real targets may live in
            // subdirectory CMakeLists (src/, lib/) behind the root
            // file's add_subdirectory() calls, so a root-only scan
            // misclassified a compiled C library as header-only.
            !cmake_has_compiled_targets(&text) && !tree_has_compiled_cmake_targets(root)
        }
        BuildSystem::Direct => primary.sources.is_empty() && !headers.is_empty(),
        _ => false,
    };
    if !header_only {
        return (false, None);
    }
    // Main header preference: include/<project>/*.h* (single),
    // else a header whose stem matches the CMake project name,
    // else the sole public header, else None (build falls back to
    // including every public header).
    let project = cmake_project_name(root);
    let mut main_header: Option<String> = None;
    if let Some(project) = &project {
        let dir = root.join("include").join(project);
        let mut nested: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| matches!(e, "h" | "hh" | "hpp" | "hxx"))
                {
                    if let Ok(rel) = path.strip_prefix(root) {
                        nested.push(rel.display().to_string().replace('\\', "/"));
                    }
                }
            }
        }
        nested.sort();
        if nested.len() == 1 {
            main_header = nested.into_iter().next();
        }
    }
    if main_header.is_none() {
        if let Some(project) = &project {
            main_header = headers
                .iter()
                .find(|h| {
                    Path::new(h)
                        .file_stem()
                        .is_some_and(|s| s.to_string_lossy() == *project)
                })
                .cloned();
        }
    }
    if main_header.is_none() && headers.len() == 1 {
        main_header = headers.into_iter().next();
    }
    (true, main_header)
}

fn cmake_project_name(root: &Path) -> Option<String> {
    let text = read_lossy(&root.join("CMakeLists.txt"));
    let pos = text.find("project(")?;
    let rest = &text[pos + "project(".len()..];
    let end = rest.find(|c: char| c.is_whitespace() || c == ')')?;
    let name = rest[..end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

const QNX_MARKERS: [&str; 4] = ["__QNX__", "__QNXNTO__", "_QNX_SOURCE", "nto-qnx"];

/// Bounded scan for existing QNX support (§5.17.3): source and CI
/// files mentioning any QNX marker. Returns up to 10 repo-relative
/// example paths, sorted.
fn scan_existing_qnx(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, depth: usize, checked: &mut usize, out: &mut Vec<PathBuf>) {
        if depth > 3 || out.len() >= 10 || *checked >= 400 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') && name != ".github" {
                continue;
            }
            if path.is_dir() {
                if name != ".git" && name != "build" {
                    walk(&path, depth + 1, checked, out);
                }
                continue;
            }
            let is_source = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "yml" | "yaml" | "cmake"));
            if !is_source && name != "CMakeLists.txt" {
                continue;
            }
            *checked += 1;
            if QNX_MARKERS.iter().any(|m| read_lossy(&path).contains(m)) {
                out.push(path);
                if out.len() >= 10 {
                    return;
                }
            }
        }
    }
    let mut found: Vec<PathBuf> = Vec::new();
    let mut checked = 0usize;
    walk(root, 0, &mut checked, &mut found);
    let mut rel: Vec<String> = found
        .iter()
        .map(|p| match p.strip_prefix(root) {
            Ok(r) => r.display().to_string().replace('\\', "/"),
            Err(_) => p.display().to_string(),
        })
        .collect();
    rel.sort();
    rel
}

/// §5.6.5 Makefile injection risks: patterns that may ignore the
/// injected environment variables.
fn make_risk_notes(text: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let hardcoded = Regex::new(r"(?m)^\s*(CC|CXX|CPP)\s*[:+?]?=\s*(gcc|cc|g\+\+|c\+\+)\b")
        .unwrap()
        .is_match(text);
    if hardcoded {
        notes.push(
            "hardcodes gcc/cc instead of $(CC); environment injection may be ignored".into(),
        );
    }
    if !text.contains("$(CC)") && !text.contains("${CC}") {
        notes.push("never uses $(CC); the injected CC will have no effect".into());
    }
    let cflags_assign = Regex::new(r"(?m)^\s*CFLAGS\s*[:?]?=").unwrap().is_match(text);
    if cflags_assign {
        notes.push(
            "assigns CFLAGS (not ?=); injected CFLAGS will be overridden by the file".into(),
        );
    }
    notes
}

/// Top-level C/C++ files for the Direct fallback (§5.5.2).
fn loose_sources(root: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_source = path
                .extension()
                .map(|ext| {
                    ["c", "cc", "cpp", "cxx", "C", "h", "hh", "hpp"]
                        .iter()
                        .any(|e| ext == *e)
                })
                .unwrap_or(false);
            if is_source {
                if let Some(name) = path.file_name() {
                    sources.push(PathBuf::from(name));
                }
            }
        }
    }
    sources.sort();
    sources
}

/// Nests to depth 2 (§5.5.4): root + two levels of subdirectories.
fn scan_nested(root: &Path) -> Vec<NestedBuildSystem> {
    let mut nested = Vec::new();
    scan_nested_into(root, root, 0, &mut nested);
    nested.sort_by(|a, b| a.path.cmp(&b.path));
    nested
}

fn scan_nested_into(
    root: &Path,
    dir: &Path,
    depth: u32,
    out: &mut Vec<NestedBuildSystem>,
) {
    if depth > 2 {
        return;
    }
    if dir != root {
        if let Some(system) = subdir_system(dir) {
            if let Ok(rel) = dir.strip_prefix(root) {
                out.push(NestedBuildSystem {
                    path: rel.to_path_buf(),
                    system,
                });
            }
        }
    }
    if depth == 2 {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // Skip VCS and build-output directories.
            if name.starts_with('.') || name == "build" || name == "target" {
                continue;
            }
            scan_nested_into(root, &path, depth + 1, out);
        }
    }
}

fn subdir_system(dir: &Path) -> Option<BuildSystem> {
    if dir.join("CMakeLists.txt").is_file() {
        Some(BuildSystem::Cmake)
    } else if dir.join("meson.build").is_file() {
        Some(BuildSystem::Meson)
    } else if dir.join("configure.ac").is_file()
        || dir.join("configure.in").is_file()
        || dir.join("configure").is_file()
    {
        Some(BuildSystem::Autotools)
    } else if dir.join("Makefile").is_file()
        || dir.join("makefile").is_file()
        || dir.join("GNUmakefile").is_file()
    {
        Some(BuildSystem::Make)
    } else {
        None
    }
}

fn read_lossy(path: &Path) -> String {
    std::fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// The §5.5.5 deep scan of a `CMakeLists.txt`.
pub fn analyze_cmake_lists(path: &Path) -> CmakeAnalysis {
    let text = read_lossy(path);
    let version_re = Regex::new(r"cmake_minimum_required\s*\(\s*VERSION\s+(\d+)\.(\d+)").unwrap();
    let (min_version, needs_version_bump) = match version_re.captures(&text) {
        Some(caps) => {
            let major: u32 = caps[1].parse().unwrap_or(0);
            let minor: u32 = caps[2].parse().unwrap_or(0);
            (Some(format!("{major}.{minor}")), (major, minor) < (3, 21))
        }
        None => (None, false),
    };

    // (kind, pattern) — one finding per matching line.
    let patterns: [(CmakeIssueKind, &str); 9] = [
        (CmakeIssueKind::FindPackageThreads, "find_package(Threads"),
        (CmakeIssueKind::PthreadLink, "-lpthread"),
        (CmakeIssueKind::RtLink, "-lrt"),
        (CmakeIssueKind::DlLink, "-ldl"),
        (CmakeIssueKind::LinuxDefine, "__linux__"),
        (CmakeIssueKind::UnixBlock, "if(UNIX"),
        (CmakeIssueKind::LinuxBlock, "if(LINUX"),
        (CmakeIssueKind::ProcPath, "/proc/"),
        (CmakeIssueKind::EpollLibrary, "epoll"),
    ];
    let epoll_re = Regex::new(r"find_library\([^)]*epoll").unwrap();

    let mut issues = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx as u32 + 1;
        for (kind, needle) in &patterns {
            let hit = if *kind == CmakeIssueKind::EpollLibrary {
                epoll_re.is_match(line)
            } else {
                line.contains(needle)
            };
            if hit {
                issues.push(CmakeIssue {
                    kind: *kind,
                    line: line_no,
                    text: line.trim().to_string(),
                });
            }
        }
    }

    CmakeAnalysis {
        min_version,
        needs_version_bump,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, contents: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn lone_cmake_scores_high() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
        );
        std::fs::create_dir_all(tmp.path().join("cmake")).unwrap();
        write(tmp.path(), "CMakePresets.json", "{}\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Cmake);
        // 40 + 20 (cmake/) + 10 (presets) + 15 (project) + 15 (target) + 10 (lonely) = cap 100
        assert_eq!(report.primary.confidence, 100);
        assert!(report.alternatives.is_empty());
        assert!(!report.cmake_analysis.unwrap().needs_version_bump);
    }

    #[test]
    fn minimal_cmake_scores_low() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "CMakeLists.txt", "");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Cmake);
        assert_eq!(report.primary.confidence, 50); // 40 + 10 lonely
    }

    #[test]
    fn cmake_wins_over_make_when_both_present() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(demo)\nadd_library(demo lib.c)\n",
        );
        write(tmp.path(), "Makefile", "all:\n\t$(CC) main.c\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Cmake);
        assert_eq!(report.primary.confidence, 70); // 40+15+15, no lonely bonus
    }

    #[test]
    fn autotools_and_meson_and_make_detection() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "configure.ac", "AC_INIT([x],[1])\n");
        write(tmp.path(), "Makefile.am", "lib_LTLIBRARIES =\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Autotools);
        assert_eq!(report.primary.confidence, 70); // 50 + 10 + 10 lonely

        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "meson.build", "project('x','c')\nsubdir('src')\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Meson);
        assert_eq!(report.primary.confidence, 95); // 55+20+10+10

        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "Makefile", "CC ?= gcc\nall:\n\t$(CC) main.c\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Make);
        assert_eq!(report.primary.confidence, 70); // 50 + 10 ($(CC)) + 10 lonely
    }

    #[test]
    fn loose_sources_fall_back_to_direct() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "main.c", "int main(void){return 0;}\n");
        write(tmp.path(), "util.cpp", "// util\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Direct);
        assert_eq!(report.primary.sources.len(), 2);
    }

    #[test]
    fn cmake_subdir_compiled_targets_not_header_only() {
        // §16.1 Mosquitto shape: root CMakeLists only declares an
        // INTERFACE library + add_subdirectory; the compiled
        // targets live in src/CMakeLists.txt.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(mosq)\nadd_library(common-options INTERFACE)\nadd_subdirectory(src)\n",
        );
        write(
            tmp.path(),
            "src/CMakeLists.txt",
            "custom_add_executable(mosquitto main.c net.c)\n",
        );
        write(tmp.path(), "include/mosquitto.h", "#pragma once\n");
        let report = detect_build_systems(tmp.path());
        assert!(!report.header_only, "{:?}", report);
    }

    #[test]
    fn cmake_tests_dirs_do_not_defeat_header_only() {
        // nlohmann/json shape (§16.1): INTERFACE library plus a
        // tests/ tree full of .cpp — still header-only.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(myjson)\nadd_library(myjson INTERFACE)\n",
        );
        write(tmp.path(), "include/myjson/json.hpp", "#pragma once\n");
        write(
            tmp.path(),
            "tests/CMakeLists.txt",
            "add_executable(json_test test.cpp)\n",
        );
        let report = detect_build_systems(tmp.path());
        assert!(report.header_only, "{:?}", report);
    }

    #[test]
    fn header_only_nlohmann_shape_detected_with_main_header() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.21)\nproject(myjson)\nfind_package(nlohmann_json REQUIRED)\n",
        );
        write(
            tmp.path(),
            "include/nlohmann/json.hpp",
            "#pragma once\nnamespace nlohmann { class json {}; }\n",
        );
        write(tmp.path(), "include/nlohmann/json_fwd.hpp", "#pragma once\n");
        let report = detect_build_systems(tmp.path());
        assert!(report.header_only, "{:?}", report);
        assert_eq!(
            report.main_header.as_deref(),
            None,
            "two headers in include/<project> -> no single main"
        );

        // Single-header project dir -> that header is the main one.
        let tmp2 = tempfile::tempdir().unwrap();
        write(
            tmp2.path(),
            "CMakeLists.txt",
            "project(fmtx)\nadd_library(fmtx INTERFACE)\n",
        );
        write(tmp2.path(), "include/fmtx/core.hpp", "#pragma once\n");
        let report2 = detect_build_systems(tmp2.path());
        assert!(report2.header_only);
        assert_eq!(report2.main_header.as_deref(), Some("include/fmtx/core.hpp"));
    }

    #[test]
    fn pregenerated_configure_detected_without_configure_ac() {
        // Spec 16.4.1: a shipped pre-generated `configure` (no
        // configure.ac in the repo) is Autotools with entry point
        // `configure` itself - the pipeline must not need autoreconf.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "configure",
            "#!/bin/sh\n# Generated by GNU Autoconf 2.71.\n",
        );
        write(tmp.path(), "main.c", "int main(void){return 0;}\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.primary.system, BuildSystem::Autotools, "{report:?}");
        assert_eq!(report.primary.entry_point, PathBuf::from("configure"));
    }

    #[test]
    fn system_override_forces_primary_and_recomputes_header_only() {
        // Spec 16.4.1 --build-system: forcing Direct on a
        // header-only tree keeps header_only; forcing Autotools on
        // a CMake project flips the primary and clears it.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(myjson)\nadd_library(myjson INTERFACE)\n",
        );
        write(tmp.path(), "include/myjson/json.hpp", "#pragma once\n");
        let report = detect_build_systems(tmp.path());
        assert!(report.header_only);
        let forced = report
            .clone()
            .with_system_override(tmp.path(), BuildSystem::Direct);
        assert_eq!(forced.system(), BuildSystem::Direct);
        assert!(forced.header_only, "Direct + headers only stays header-only");
        let forced = report.with_system_override(tmp.path(), BuildSystem::Autotools);
        assert_eq!(forced.system(), BuildSystem::Autotools);
        assert!(!forced.header_only, "Autotools is never header-only here");
    }

    #[test]
    fn existing_qnx_support_scanned() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(demo)\nadd_executable(demo main.c)\n",
        );
        write(tmp.path(), "main.c", "int main(void){return 0;}\n");
        write(
            tmp.path(),
            "src/platform.c",
            "#if defined(__QNX__) || defined(__QNXNTO__)\n#endif\n",
        );
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.existing_qnx_files, vec!["src/platform.c".to_string()]);
        assert!(!report.header_only);
    }

    #[test]
    fn nested_systems_found_to_depth_two_only() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "CMakeLists.txt", "project(top)\n");
        write(tmp.path(), "vendor/liba/CMakeLists.txt", "project(a)\n");
        write(tmp.path(), "vendor/libb/meson.build", "project('b','c')\n");
        write(tmp.path(), "x/y/z/CMakeLists.txt", "project(too deep)\n");
        let report = detect_build_systems(tmp.path());
        assert_eq!(report.nested.len(), 2, "{:?}", report.nested);
        assert!(report
            .nested
            .iter()
            .any(|n| n.system == BuildSystem::Cmake && n.path == Path::new("vendor/liba")));
        assert!(report
            .nested
            .iter()
            .any(|n| n.system == BuildSystem::Meson && n.path == Path::new("vendor/libb")));
    }

    #[test]
    fn cmake_analysis_finds_version_and_issues_with_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let body = [
            "cmake_minimum_required(VERSION 3.14)",          // 1
            "project(demo C)",                                // 2
            "find_package(Threads REQUIRED)",                 // 3
            "add_compile_definitions(__linux__)",             // 4
            "if(UNIX)",                                       // 5
            "endif()",                                        // 6
            "if(LINUX)",                                      // 7
            "endif()",                                        // 8
            "add_executable(demo main.c)",                    // 9
            "target_link_libraries(demo pthread rt dl)",      // 10
            "set(PROC_PATH /proc/self/exe)",                  // 11
            "find_library(EPOLL_LIB NAMES epoll)",            // 12
        ]
        .join("\n")
            + "\n";
        // Note: line 10 uses bare lib names; the -l forms are below.
        let body = body.replace(
            "target_link_libraries(demo pthread rt dl)",
            "target_link_libraries(demo -lpthread -lrt -ldl)",
        );
        write(tmp.path(), "CMakeLists.txt", &body);
        let analysis = analyze_cmake_lists(&tmp.path().join("CMakeLists.txt"));
        assert_eq!(analysis.min_version.as_deref(), Some("3.14"));
        assert!(analysis.needs_version_bump);
        let kinds: Vec<(CmakeIssueKind, u32)> =
            analysis.issues.iter().map(|i| (i.kind, i.line)).collect();
        assert!(kinds.contains(&(CmakeIssueKind::FindPackageThreads, 3)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::LinuxDefine, 4)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::UnixBlock, 5)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::LinuxBlock, 7)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::PthreadLink, 10)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::RtLink, 10)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::DlLink, 10)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::ProcPath, 11)), "{kinds:?}");
        assert!(kinds.contains(&(CmakeIssueKind::EpollLibrary, 12)), "{kinds:?}");
    }

    #[test]
    fn makefile_risk_notes_flag_hardcoded_gcc() {
        let notes = make_risk_notes("CC = gcc\nCFLAGS = -O2 -Wall\nall:\n\tgcc main.c\n");
        assert!(notes.iter().any(|n| n.contains("hardcodes gcc")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("never uses $(CC)")), "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("assigns CFLAGS")), "{notes:?}");
    }

    #[test]
    fn render_matches_spec_shape() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.14)\nproject(d)\nadd_executable(d m.c)\nfind_package(Threads REQUIRED)\n",
        );
        let report = detect_build_systems(tmp.path());
        let text = report.render();
        assert!(text.contains("Build System Detection:"), "{text}");
        assert!(text.contains("CMake detected (confidence:"), "{text}");
        assert!(text.contains("Entry point: CMakeLists.txt"), "{text}");
        assert!(text.contains("(QNX needs 3.21+)"), "{text}");
        assert!(text.contains("find_package(Threads)"), "{text}");
    }
}
