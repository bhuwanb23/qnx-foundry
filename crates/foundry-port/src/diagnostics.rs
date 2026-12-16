//! Stage 6 — error parsing & diagnostic extraction (§5.8).
//!
//! Turns raw `qcc`/build output into rich [`PortDiagnostic`]s in
//! five passes (§5.8.3): line classification, grouping continuations
//! (caret/context lines, notes, template chains) onto their primary
//! diagnostic, include-chain resolution, deduplication, and linker
//! error normalization. The core crate's simpler parser stays for
//! scaffold; the port loop needs the §5.8.2 fields (include chain,
//! error code, linker symbol, diagnostic id).
//!
//! After parsing, [`categorize`] buckets diagnostics (§5.8.4) and
//! [`priority_order`] arranges them for the rule matcher (§5.8.5):
//! cascade roots (missing headers) first, then linker errors, then
//! fatal errors, then everything else in file/line order.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::convergence;

/// Severity as reported by the compiler (§5.8.2). `FatalError` is
/// kept distinct from `Error`: compilation halted at that point, so
/// later diagnostics cannot be trusted the same way (§5.8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagSeverity {
    /// `error:`
    Error,
    /// `fatal error:` — compilation of that file stopped.
    FatalError,
    /// `warning:`
    Warning,
    /// `note:` — elaboration attached to another diagnostic.
    Note,
}

impl DiagSeverity {
    /// Lowercase label as printed by qcc.
    pub fn as_str(self) -> &'static str {
        match self {
            DiagSeverity::Error => "error",
            DiagSeverity::FatalError => "fatal error",
            DiagSeverity::Warning => "warning",
            DiagSeverity::Note => "note",
        }
    }

    /// True for anything that stops the build or a file's compilation.
    pub fn is_error(self) -> bool {
        matches!(self, DiagSeverity::Error | DiagSeverity::FatalError)
    }
}

impl std::fmt::Display for DiagSeverity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One parsed diagnostic (§5.8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortDiagnostic {
    /// File path relative to the project root (`<linker>` synthetic
    /// for linker errors, §5.8.3 pass 5).
    pub file: String,
    /// 1-based line; 0 for linker errors.
    pub line: u32,
    /// 1-based column; 0 when absent.
    pub column: u32,
    /// Reporting severity.
    pub severity: DiagSeverity,
    /// Full message text (trailing `[-W…]` code stripped into `code`).
    pub message: String,
    /// Compiler error code such as `-Wunused-variable`, when present.
    pub code: Option<String>,
    /// Files that included their way to this diagnostic (§5.8.3 pass 3),
    /// outermost first.
    pub include_chain: Vec<String>,
    /// Continuation lines grouped onto this diagnostic: source context,
    /// caret pointer, elaborating notes, template-expansion chain.
    pub continuations: Vec<String>,
    /// Undefined symbol for linker errors (§5.8.3 pass 5).
    pub symbol: Option<String>,
    /// Template instantiation sites (`required from here` notes),
    /// first = original call site (§5.17.4). Empty for plain errors.
    #[serde(default)]
    pub instantiation_sites: Vec<(String, u32)>,
    /// Identity hash over (file, line, first message line) — the same
    /// fingerprint the convergence check uses (§5.2.3), so iteration
    /// comparisons and dedup agree.
    pub id: u64,
}

impl PortDiagnostic {
    /// First line of the message (continuations live separately).
    pub fn first_line(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }

    /// Original call site for template-instantiation errors
    /// (§5.17.4): the first `required from here` location.
    pub fn template_root(&self) -> Option<&(String, u32)> {
        self.instantiation_sites.first()
    }

    /// Builds a diagnostic, computing `id` from the fingerprint inputs.
    // One parameter per struct field by design (parser construction sites).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        file: String,
        line: u32,
        column: u32,
        severity: DiagSeverity,
        message: String,
        code: Option<String>,
        include_chain: Vec<String>,
        continuations: Vec<String>,
        symbol: Option<String>,
    ) -> Self {
        let id = convergence::fingerprint(
            &file,
            line,
            message.lines().next().unwrap_or("").trim(),
        );
        Self {
            file,
            line,
            column,
            severity,
            message,
            code,
            include_chain,
            continuations,
            symbol,
            instantiation_sites: Vec::new(),
            id,
        }
    }
}

/// Fingerprint set of a diagnostic list, for convergence (§5.2.3).
pub fn fingerprint_set(diagnostics: &[PortDiagnostic]) -> HashSet<u64> {
    diagnostics.iter().map(|d| d.id).collect()
}

/// Pre-rule-match bucket (§5.8.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagCategory {
    /// `fatal error: <header>: No such file or directory`.
    MissingHeader(String),
    /// `undefined reference to 'symbol'`.
    UndefinedSymbol(String),
    /// `'NAME' was not declared …` (macro or function).
    UndefinedMacro(String),
    /// Any other linker-produced error.
    LinkerError,
    /// Everything else (often cascade fallout).
    Other,
}

/// Buckets one diagnostic (§5.8.4).
pub fn categorize(diag: &PortDiagnostic) -> DiagCategory {
    if diag.file == "<linker>" {
        return match &diag.symbol {
            Some(symbol) => DiagCategory::UndefinedSymbol(symbol.clone()),
            None => DiagCategory::LinkerError,
        };
    }
    if diag.severity == DiagSeverity::FatalError {
        if let Some(header) = missing_header(&diag.message) {
            return DiagCategory::MissingHeader(header);
        }
    }
    if let Some(symbol) = undefined_reference(&diag.message) {
        return DiagCategory::UndefinedSymbol(symbol);
    }
    if let Some(name) = not_declared(&diag.message) {
        return DiagCategory::UndefinedMacro(name);
    }
    DiagCategory::Other
}

fn missing_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?P<header>[^\s:']+): No such file or directory").unwrap())
}

fn undefined_ref_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"undefined reference to [`'\u{2018}]?(?P<sym>[A-Za-z_][\w$]*)").unwrap()
    })
}

fn not_declared_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"['\u{2018}](?P<name>[A-Za-z_]\w*)['\u{2019}] was not declared").unwrap()
    })
}

fn missing_header(message: &str) -> Option<String> {
    missing_header_re()
        .captures(message)
        .map(|c| c["header"].to_string())
}

fn undefined_reference(message: &str) -> Option<String> {
    undefined_ref_re()
        .captures(message)
        .map(|c| c["sym"].to_string())
}

fn not_declared(message: &str) -> Option<String> {
    not_declared_re()
        .captures(message)
        .map(|c| c["name"].to_string())
}

/// Orders diagnostics for the rule matcher (§5.8.5): cascade roots
/// (missing headers, ranked by how many later same-file errors they
/// likely cause) first, then linker errors, then fatal errors, then
/// the rest in file/line order. Stable for equal keys.
pub fn priority_order(diagnostics: &[PortDiagnostic]) -> Vec<PortDiagnostic> {
    fn affected(diags: &[PortDiagnostic], idx: usize) -> usize {
        let file = &diags[idx].file;
        diags[idx + 1..].iter().filter(|d| &d.file == file).count()
    }
    fn rank(diag: &PortDiagnostic) -> u8 {
        match categorize(diag) {
            DiagCategory::MissingHeader(_) => 0,
            // Template-instantiation errors (§5.17.4) come right
            // after plain cascade roots, at the linker tier.
            _ if !diag.instantiation_sites.is_empty() => 1,
            DiagCategory::LinkerError | DiagCategory::UndefinedSymbol(_) => 1,
            _ if diag.severity == DiagSeverity::FatalError => 2,
            _ => 3,
        }
    }

    let mut indexed: Vec<(usize, &PortDiagnostic)> = diagnostics.iter().enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| {
                if rank(a) == 0 {
                    affected(diagnostics, *ib).cmp(&affected(diagnostics, *ia))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| ia.cmp(ib))
    });
    indexed.into_iter().map(|(_, d)| d.clone()).collect()
}

// ---------------------------------------------------------------------
// The five parsing passes (§5.8.3)

enum Classified {
    /// `<file>:<line>[:<col>]: <severity>: <message>`
    Primary {
        file: String,
        line: u32,
        column: u32,
        severity: DiagSeverity,
        message: String,
        code: Option<String>,
    },
    /// `In file included from …` / `from …` context line.
    IncludeContext(String),
    /// Linker error line (normalized later).
    Linker(String),
    /// Caret/context/template continuation line.
    Continuation(String),
    /// Driver/invocation/meta line: skipped.
    Skip,
}

fn primary_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?P<file>.+?):(?P<line>\d+)(?::(?P<col>\d+))?:\s+(?P<sev>fatal error|error|warning|note):\s*(?P<msg>.*)$",
        )
        .unwrap()
    })
}

fn code_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?P<msg>.*?)\s*\[(?P<code>-W[^\]]+)\]\s*$").unwrap())
}

fn include_context_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:In file included from|from)\s+(?P<loc>.+?):\d+(?::\d+)?\s*,?:?\s*$").unwrap()
    })
}

fn classify_line(line: &str) -> Classified {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Classified::Skip;
    }
    // Include-context lines (§5.8.3 pass 1).
    if let Some(caps) = include_context_re().captures(trimmed) {
        return Classified::IncludeContext(caps["loc"].trim().to_string());
    }
    // Linker lines: `ld:` prefix, or an undefined-reference line
    // without a file:line shape. (File-shaped undefined references,
    // e.g. `main.o: in function 'f': …undefined reference…`, also
    // land here via the contains check below.)
    if trimmed.starts_with("ld:") || trimmed.contains("undefined reference to") {
        // A primary-shaped line whose message merely mentions an
        // undefined reference is still a linker-style error for our
        // purposes only when it lacks a source location shape;
        // location-shaped lines fall through to Primary.
        if !primary_re().is_match(trimmed) {
            return Classified::Linker(trimmed.to_string());
        }
    }
    if let Some(caps) = primary_re().captures(line) {
        let severity = match &caps["sev"] {
            "fatal error" => DiagSeverity::FatalError,
            "warning" => DiagSeverity::Warning,
            "note" => DiagSeverity::Note,
            _ => DiagSeverity::Error,
        };
        let raw_msg = caps["msg"].trim_end().to_string();
        let (message, code) = match code_suffix_re().captures(&raw_msg) {
            Some(c) => (
                c["msg"].trim_end().to_string(),
                Some(c["code"].to_string()),
            ),
            None => (raw_msg, None),
        };
        return Classified::Primary {
            file: caps["file"].trim().to_string(),
            line: caps["line"].parse().unwrap_or(0),
            column: caps["col"].parse().unwrap_or(0),
            severity,
            message,
            code,
        };
    }
    // Driver / invocation meta lines: build progress, make chatter,
    // echoed compiler invocations.
    if is_driver_line(trimmed) {
        return Classified::Skip;
    }
    Classified::Continuation(line.to_string())
}

fn is_driver_line(trimmed: &str) -> bool {
    // `[ 42%] Building C object …`, `Consolidate compiler generated
    // dependencies of target …`, `Built target …`, make recursive
    // chatter, and echoed compile commands.
    if trimmed.starts_with('[') && trimmed.contains('%') {
        return true;
    }
    for prefix in [
        "Consolidate compiler generated dependencies",
        "Built target",
        "Scanning dependencies",
        "make[",
        "gmake",
        "ninja:",
        "Entering directory",
        "Leaving directory",
    ] {
        if trimmed.starts_with(prefix) {
            return true;
        }
    }
    // Echoed compiler invocation: starts with a compiler program
    // token and carries -o/-c flags.
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let prog = first.rsplit(['/', '\\']).next().unwrap_or(first);
    if matches!(prog, "qcc" | "q++" | "gcc" | "g++" | "cc" | "c++")
        && (trimmed.contains(" -o ") || trimmed.contains(" -c "))
    {
        return true;
    }
    false
}

/// Normalizes a compiler-reported path to repo-relative `/` form.
fn normalize_path(file: &str, repo_root: &Path) -> String {
    let mut path = file.replace('\\', "/");
    let root = repo_root.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    if !root.is_empty() {
        if let Some(rel) = path.strip_prefix(root).and_then(|r| r.strip_prefix('/')) {
            path = rel.to_string();
        }
    }
    while let Some(stripped) = path.strip_prefix("./") {
        path = stripped.to_string();
    }
    path
}

/// Parses complete build output into diagnostics (§5.8.3).
pub fn parse_diagnostics(output: &str, repo_root: &Path) -> Vec<PortDiagnostic> {
    let mut diagnostics: Vec<PortDiagnostic> = Vec::new();
    let mut pending_chain: Vec<String> = Vec::new();
    let mut seen: HashSet<u64> = HashSet::new();

    for line in output.lines() {
        match classify_line(line) {
            Classified::Skip => {}
            Classified::IncludeContext(loc) => {
                pending_chain.push(normalize_path(&loc, repo_root));
            }
            Classified::Continuation(text) => {
                if let Some(last) = diagnostics.last_mut() {
                    last.continuations.push(text);
                }
            }
            Classified::Linker(text) => {
                let symbol = undefined_reference(&text);
                let diag = PortDiagnostic::new(
                    "<linker>".into(),
                    0,
                    0,
                    DiagSeverity::Error,
                    text,
                    None,
                    std::mem::take(&mut pending_chain),
                    Vec::new(),
                    symbol,
                );
                if seen.insert(diag.id) {
                    diagnostics.push(diag);
                }
            }
            Classified::Primary {
                file,
                line: line_no,
                column,
                severity,
                message,
                code,
            } => {
                if severity == DiagSeverity::Note {
                    // Notes elaborate the previous diagnostic (§5.8.3
                    // pass 2); standalone notes become their own entry.
                    let text = format!("{file}:{line_no}: note: {message}");
                    if let Some(last) = diagnostics.last_mut() {
                        last.continuations.push(text);
                        continue;
                    }
                }
                let diag = PortDiagnostic::new(
                    normalize_path(&file, repo_root),
                    line_no,
                    column,
                    severity,
                    message,
                    code,
                    std::mem::take(&mut pending_chain),
                    Vec::new(),
                    None,
                );
                if seen.insert(diag.id) {
                    diagnostics.push(diag);
                }
            }
        }
    }
    // Template chains (§5.17.4): pull `required from here` sites out
    // of the grouped continuations.
    for diag in &mut diagnostics {
        diag.instantiation_sites = extract_instantiation_sites(&diag.continuations, repo_root);
    }
    diagnostics
}

/// Extracts `required from here` locations from continuation lines
/// (§5.17.4), outermost call site first.
fn extract_instantiation_sites(continuations: &[String], repo_root: &Path) -> Vec<(String, u32)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(?P<file>.+?):(?P<line>\d+)(?::\d+)?:.*required from here").unwrap()
    });
    let mut sites = Vec::new();
    for line in continuations {
        if let Some(caps) = re.captures(line.trim()) {
            let file = normalize_path(caps["file"].trim(), repo_root);
            let line_no: u32 = caps["line"].parse().unwrap_or(0);
            if !sites.contains(&(file.clone(), line_no)) {
                sites.push((file, line_no));
            }
        }
    }
    sites
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        PathBuf::from("/repo")
    }

    #[test]
    fn grouped_caret_and_context() {
        let out = "\
src/main.c:42:13: error: 'epoll_create1' was not declared in this scope\n\
   42 |   int fd = epoll_create1(0);\n\
      |            ^~~~~~~~~~~~~\n\
src/main.c:42:13: note: suggested alternative: 'pipe2'\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1, "{diags:?}");
        let d = &diags[0];
        assert_eq!(d.file, "src/main.c");
        assert_eq!(d.line, 42);
        assert_eq!(d.column, 13);
        assert_eq!(d.severity, DiagSeverity::Error);
        assert!(d.message.contains("epoll_create1"), "{}", d.message);
        assert_eq!(d.continuations.len(), 3, "{:?}", d.continuations);
    }

    #[test]
    fn fatal_missing_header_categorized() {
        let out = "src/net.c:5:10: fatal error: sys/epoll.h: No such file or directory\n\
                   compilation terminated.\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, DiagSeverity::FatalError);
        assert_eq!(
            categorize(&diags[0]),
            DiagCategory::MissingHeader("sys/epoll.h".into())
        );
    }

    #[test]
    fn include_chain_resolved() {
        let out = "\
In file included from src/main.c:3:\n\
                 from src/wrap.h:10:\n\
src/impl.h:7:5: error: 'EPOLLIN' was not declared in this scope\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].include_chain,
            vec!["src/main.c".to_string(), "src/wrap.h".to_string()]
        );
        assert_eq!(
            categorize(&diags[0]),
            DiagCategory::UndefinedMacro("EPOLLIN".into())
        );
    }

    #[test]
    fn linker_errors_normalized() {
        let out = "\
/opt/qcc -Vgcc_ntox86_64 -o demo main.o\n\
ld: undefined reference to 'pthread_create'\n\
main.o: in function `main':\n\
undefined reference to `epoll_create1'\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert_eq!(diags[0].file, "<linker>");
        assert_eq!(diags[0].line, 0);
        assert_eq!(diags[0].symbol.as_deref(), Some("pthread_create"));
        assert_eq!(diags[1].symbol.as_deref(), Some("epoll_create1"));
        assert_eq!(
            categorize(&diags[0]),
            DiagCategory::UndefinedSymbol("pthread_create".into())
        );
    }

    #[test]
    fn dedup_first_wins_and_driver_lines_skipped() {
        let out = "\
[ 42%] Building C object CMakeFiles/demo.dir/main.c.o\n\
Consolidate compiler generated dependencies of target demo\n\
src/main.c:1:1: error: boom\n\
src/main.c:1:1: error: boom\n\
Built target demo\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1, "{diags:?}");
    }

    #[test]
    fn error_code_captured_and_stripped() {
        let out = "src/a.c:9:3: error: unused variable [-Werror=unused-variable]\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags[0].code.as_deref(), Some("-Werror=unused-variable"));
        assert!(!diags[0].message.contains("-Werror"), "{}", diags[0].message);
    }

    #[test]
    fn absolute_paths_normalized_to_relative() {
        let out = "/repo/src/deep/main.c:3:1: error: x\nother/main.c:4:1: error: y\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags[0].file, "src/deep/main.c");
        assert_eq!(diags[1].file, "other/main.c");
    }

    #[test]
    fn template_chain_attaches_as_continuations() {
        let out = "\
src/tmpl.cpp:20:9: error: no matching function for call\n\
src/tmpl.cpp: In instantiation of 'void f<int>()' [with T = int]:\n\
src/tmpl.cpp:8:2:   required from here\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0]
            .continuations
            .iter()
            .any(|c| c.contains("required from here")));
    }

    #[test]
    fn priority_order_cascade_root_first() {
        let out = "\
src/net.c:5:10: fatal error: sys/epoll.h: No such file or directory\n\
src/net.c:20:5: error: 'EPOLLIN' was not declared in this scope\n\
src/net.c:21:5: error: 'epoll_ctl' was not declared in this scope\n\
ld: undefined reference to 'socket'\n\
src/other.c:1:1: error: something else\n";
        let diags = parse_diagnostics(out, &root());
        let ordered = priority_order(&diags);
        assert_eq!(ordered.len(), 5);
        assert_eq!(
            categorize(&ordered[0]),
            DiagCategory::MissingHeader("sys/epoll.h".into())
        );
        assert_eq!(ordered[1].file, "<linker>", "{:?}", ordered[1]);
        assert_eq!(ordered[4].file, "src/other.c");
    }

    #[test]
    fn fingerprint_matches_convergence_identity() {
        let out = "src/a.c:7:99: error: boom\n";
        let diags = parse_diagnostics(out, &root());
        // Column differs (99 vs anything) — id must equal the
        // column-free convergence fingerprint.
        assert_eq!(
            diags[0].id,
            convergence::fingerprint("src/a.c", 7, "boom")
        );
        assert_eq!(
            fingerprint_set(&diags),
            HashSet::from([diags[0].id])
        );
    }

    #[test]
    fn perf_parse_1000_diagnostics() {
        // §5.16.3 target: <1s for 1000 diagnostics on an SDP host;
        // debug-build bound here is 10× looser.
        let mut out = String::new();
        for i in 0..1000 {
            out.push_str(&format!(
                "src/f{}.c:{}:5: error: 'sym{i}' was not declared in this scope\n",
                i % 50,
                i + 1
            ));
        }
        let start = std::time::Instant::now();
        let diags = parse_diagnostics(&out, &root());
        let elapsed = start.elapsed();
        assert_eq!(diags.len(), 1000);
        assert!(elapsed.as_secs() < 10, "parse took {elapsed:?}");
    }

    #[test]
    fn template_chain_extracts_instantiation_sites() {
        // §5.17.4: gcc-style chain — error at the template
        // definition, `required from here` notes down to the call.
        let out = "\
include/wrap.hpp:42:9: error: no matching function for call to 'boost(value)'\n\
include/wrap.hpp: In instantiation of 'wrapper<T>::run()':\n\
src/main.cpp:17:3: note:   required from here\n\
src/main.cpp:23:5: note:   required from here\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1, "{diags:?}");
        let diag = &diags[0];
        assert_eq!(diag.file, "include/wrap.hpp");
        assert_eq!(
            diag.template_root(),
            Some(&("src/main.cpp".to_string(), 17)),
            "{diag:?}"
        );
        assert_eq!(diag.instantiation_sites.len(), 2);
    }

    #[test]
    fn circular_include_chain_is_recorded_in_order() {
        // §5.17.5: a.h includes b.h includes a.h; the fatal error's
        // chain must preserve outermost-first order.
        let out = "\
In file included from src/a.h:3,\n\
                 from src/b.h:7,\n\
                 from src/main.c:1:\n\
src/b.h:2:10: fatal error: sys/epoll.h: No such file or directory\n";
        let diags = parse_diagnostics(out, &root());
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].file, "src/b.h");
        assert_eq!(
            diags[0].include_chain,
            vec![
                "src/a.h".to_string(),
                "src/b.h".to_string(),
                "src/main.c".to_string()
            ],
            "{:?}",
            diags[0]
        );
    }
}
