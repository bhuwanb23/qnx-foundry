//! Parsing GCC-style compiler output into structured diagnostics.
//!
//! `qcc` is a GCC driver, so its messages look like:
//! `file.c:12:5: error: unknown type name 'foo_t'`
//! Linker messages often have no file or line, for example
//! `undefined reference to ...`.
//!
//! GCC also prints continuation lines (the offending source line and a
//! caret marker). Those lines are appended to the previous diagnostic so
//! the message a user sees keeps its context.

use std::fmt;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Severity as reported by the compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Informational note attached to another message.
    Note,
    /// Warning, compilation continues.
    Warning,
    /// Error, compilation stops.
    Error,
}

impl Severity {
    /// Lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Note => "note",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One compiler or linker message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Source file, when the message names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 1-based line number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// 1-based column number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// Message severity.
    pub severity: Severity,
    /// Message text, including any continuation lines.
    pub message: String,
}

impl Diagnostic {
    /// Stable identity used to compare two build attempts.
    ///
    /// Ignores column numbers so that whitespace-only source edits do not
    /// look like new problems.
    pub fn key(&self) -> String {
        format!(
            "{}:{}:{}:{}",
            self.file.as_deref().unwrap_or("-"),
            self.line
                .map(|l| l.to_string())
                .unwrap_or_else(|| "-".into()),
            self.severity,
            self.message.split('\n').next().unwrap_or("").trim()
        )
    }

    /// True when this message stops the build.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            f.write_str(file)?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
                if let Some(col) = self.column {
                    write!(f, ":{col}")?;
                }
            }
            f.write_str(": ")?;
        }
        write!(f, "{}: {}", self.severity, self.message)
    }
}

fn location_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?P<file>.+?):(?P<line>\d+):(?P<col>\d+):\s+(?P<sev>fatal error|error|warning|note):\s*(?P<msg>.*)$")
            .expect("valid diagnostics regex")
    })
}

fn line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?P<file>.+?):(?P<line>\d+):\s+(?P<sev>fatal error|error|warning|note):\s*(?P<msg>.*)$")
            .expect("valid diagnostics regex")
    })
}

fn linker_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(undefined reference to|cannot find -l|ld returned \d+ exit status|multiple definition of|relocation .* (?:can not|cannot) be used)",
        )
        .expect("valid linker regex")
    })
}

fn severity_from(text: &str) -> Severity {
    match text {
        "note" => Severity::Note,
        "warning" => Severity::Warning,
        _ => Severity::Error,
    }
}

fn is_continuation(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    line.starts_with(' ')
        || line.starts_with('\t')
        || trimmed.starts_with('^')
        || trimmed.starts_with('|')
        || trimmed.starts_with("In file included from")
}

/// Parses compiler output into diagnostics.
///
/// Lines that are not messages and not continuations are dropped (they are
/// usually progress noise such as the command line echo).
pub fn parse(output: &str) -> Vec<Diagnostic> {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    for raw in output.lines() {
        let line = raw.trim_end();

        if let Some(caps) = location_regex().captures(line) {
            diagnostics.push(Diagnostic {
                file: Some(caps["file"].trim().to_string()),
                line: caps["line"].parse().ok(),
                column: caps["col"].parse().ok(),
                severity: severity_from(&caps["sev"]),
                message: caps["msg"].trim().to_string(),
            });
            continue;
        }

        if let Some(caps) = line_regex().captures(line) {
            diagnostics.push(Diagnostic {
                file: Some(caps["file"].trim().to_string()),
                line: caps["line"].parse().ok(),
                column: None,
                severity: severity_from(&caps["sev"]),
                message: caps["msg"].trim().to_string(),
            });
            continue;
        }

        if linker_regex().is_match(line) {
            diagnostics.push(Diagnostic {
                file: None,
                line: None,
                column: None,
                severity: Severity::Error,
                message: line.trim().to_string(),
            });
            continue;
        }

        if is_continuation(line) {
            if let Some(last) = diagnostics.last_mut() {
                last.message.push('\n');
                last.message.push_str(line);
            }
            continue;
        }
    }

    diagnostics
}

/// True when `output` contains at least one error.
pub fn has_error(output: &str) -> bool {
    parse(output).iter().any(Diagnostic::is_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_error_with_file_line_column() {
        let diags = parse("src/main.c:12:5: error: unknown type name 'foo_t'");
        assert_eq!(diags.len(), 1);
        let d = &diags[0];
        assert_eq!(d.file.as_deref(), Some("src/main.c"));
        assert_eq!(d.line, Some(12));
        assert_eq!(d.column, Some(5));
        assert_eq!(d.severity, Severity::Error);
        assert_eq!(d.message, "unknown type name 'foo_t'");
    }

    #[test]
    fn parses_warning_and_note() {
        let diags = parse("a.c:1:1: warning: unused variable 'x'\na.c:2:1: note: declared here");
        assert_eq!(diags.len(), 2);
        assert_eq!(diags[0].severity, Severity::Warning);
        assert_eq!(diags[1].severity, Severity::Note);
    }

    #[test]
    fn parses_without_column() {
        let diags = parse("b.c:7: error: expected ';'");
        assert_eq!(diags[0].column, None);
        assert_eq!(diags[0].line, Some(7));
    }

    #[test]
    fn keeps_windows_absolute_paths() {
        let diags = parse(r"C:\src\app\main.c:3:9: error: bad token");
        assert_eq!(diags[0].file.as_deref(), Some(r"C:\src\app\main.c"));
        assert_eq!(diags[0].line, Some(3));
    }

    #[test]
    fn appends_continuation_lines() {
        let diags = parse("main.c:10:5: error: unknown type name 'foo_t'\n    foo_t x;\n    ^~~~~");
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("foo_t x;"));
        assert!(diags[0].message.contains('^'));
    }

    #[test]
    fn continuation_before_any_message_is_ignored() {
        let diags = parse("    ^\nmain.c:1:1: warning: only one");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].message, "only one");
    }

    #[test]
    fn captures_linker_errors_without_location() {
        let diags = parse("ld: undefined reference to `epoll_create1'\ncollect2: error: ld returned 1 exit status");
        assert_eq!(diags.len(), 2);
        assert!(diags.iter().all(|d| d.is_error()));
        assert!(diags[0].file.is_none());
    }

    #[test]
    fn ignores_progress_noise() {
        let diags = parse("Building file: ../src/main.cpp\nFinished building: main.o\n");
        assert!(diags.is_empty());
    }

    #[test]
    fn key_ignores_column() {
        let a = parse("x.c:5:1: error: boom").remove(0);
        let b = parse("x.c:5:9: error: boom").remove(0);
        assert_eq!(a.key(), b.key());
    }

    #[test]
    fn display_includes_location() {
        let d = parse("x.c:5:2: error: boom").remove(0);
        assert_eq!(d.to_string(), "x.c:5:2: error: boom");
    }

    #[test]
    fn has_error_ignores_warnings() {
        assert!(!has_error("a.c:1:1: warning: careful"));
        assert!(has_error("a.c:1:1: error: broken"));
    }
}
