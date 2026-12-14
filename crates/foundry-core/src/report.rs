//! One report model, four outputs.
//!
//! Every feature builds a [`Report`] of [`Finding`]s. Rendering then
//! produces terminal text, Markdown, HTML, or JSON. Because the data is
//! structured first, tests check content without parsing colours, and CI
//! can read a single `verdict` field.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Severity shared by every feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    /// Explicitly verified as correct.
    Pass,
    /// Informational only.
    Info,
    /// Should be fixed.
    Warning,
    /// Behaviour or API change; must be addressed.
    Breaking,
    /// Stops compilation or execution.
    Critical,
}

impl Severity {
    /// Rank for sorting: critical first.
    pub fn rank(self) -> u8 {
        match self {
            Severity::Critical => 0,
            Severity::Breaking => 1,
            Severity::Warning => 2,
            Severity::Info => 3,
            Severity::Pass => 4,
        }
    }

    /// Uppercase label used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Critical => "CRITICAL",
            Severity::Breaking => "BREAKING",
            Severity::Warning => "WARNING",
            Severity::Info => "INFO",
            Severity::Pass => "PASS",
        }
    }

    fn ansi(self) -> &'static str {
        match self {
            Severity::Critical => "\x1b[1;31m",
            Severity::Breaking => "\x1b[35m",
            Severity::Warning => "\x1b[33m",
            Severity::Info => "\x1b[36m",
            Severity::Pass => "\x1b[32m",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Severity::Critical => "!!!",
            Severity::Breaking => " ! ",
            Severity::Warning => " * ",
            Severity::Info => " i ",
            Severity::Pass => " + ",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One problem or confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Rule or check identifier, used for grouping.
    pub id: String,
    /// How serious it is.
    pub severity: Severity,
    /// Short category, for example `header` or `link`.
    pub category: String,
    /// File the finding is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 1-based line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// What was found.
    pub message: String,
    /// What to do about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl Finding {
    /// Creates a finding.
    pub fn new(
        id: impl Into<String>,
        severity: Severity,
        category: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            severity,
            category: category.into(),
            file: None,
            line: None,
            message: message.into(),
            suggestion: None,
        }
    }

    /// Attaches a file and line.
    pub fn at(mut self, file: impl Into<String>, line: Option<u32>) -> Self {
        self.file = Some(file.into());
        self.line = line;
        self
    }

    /// Attaches a suggestion.
    pub fn suggest(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }
}

/// Counts by severity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// Count of critical findings.
    pub critical: usize,
    /// Count of breaking findings.
    pub breaking: usize,
    /// Count of warnings.
    pub warning: usize,
    /// Count of informational findings.
    pub info: usize,
    /// Count of passing checks.
    pub pass: usize,
    /// Total findings.
    pub total: usize,
}

impl Summary {
    fn from_findings(findings: &[Finding]) -> Self {
        let mut summary = Summary {
            total: findings.len(),
            ..Summary::default()
        };
        for finding in findings {
            match finding.severity {
                Severity::Critical => summary.critical += 1,
                Severity::Breaking => summary.breaking += 1,
                Severity::Warning => summary.warning += 1,
                Severity::Info => summary.info += 1,
                Severity::Pass => summary.pass += 1,
            }
        }
        summary
    }
}

/// Overall result, first field in the JSON output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    /// At least one critical finding.
    Failed,
    /// Breaking findings, no critical ones.
    ActionRequired,
    /// Warnings only.
    WarningsPresent,
    /// Only info and pass.
    Clean,
}

impl Verdict {
    /// Applies the verdict rules to a summary.
    pub fn from_summary(summary: &Summary) -> Self {
        if summary.critical > 0 {
            Verdict::Failed
        } else if summary.breaking > 0 {
            Verdict::ActionRequired
        } else if summary.warning > 0 {
            Verdict::WarningsPresent
        } else {
            Verdict::Clean
        }
    }

    /// Stable text for reports and CI.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Failed => "FAILED",
            Verdict::ActionRequired => "ACTION REQUIRED",
            Verdict::WarningsPresent => "WARNINGS PRESENT",
            Verdict::Clean => "CLEAN",
        }
    }

    /// True when CI should fail the job.
    pub fn is_failure(self) -> bool {
        matches!(self, Verdict::Failed)
    }

    /// Suggested next step.
    pub fn next_step(self) -> &'static str {
        match self {
            Verdict::Failed => "fix the CRITICAL findings, then run the command again",
            Verdict::ActionRequired => {
                "address the BREAKING findings before depending on this build"
            }
            Verdict::WarningsPresent => "review the warnings; they may not block you",
            Verdict::Clean => "nothing to do",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Findings collapsed by rule id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingGroup {
    /// Rule or check id.
    pub id: String,
    /// Highest severity in the group.
    pub severity: Severity,
    /// Category of the first finding.
    pub category: String,
    /// Message of the first finding.
    pub message: String,
    /// Suggestion of the first finding.
    pub suggestion: Option<String>,
    /// `file:line` locations, sorted, deduplicated.
    pub locations: Vec<String>,
}

impl FindingGroup {
    /// Number of affected locations (at least 1).
    pub fn count(&self) -> usize {
        self.locations.len().max(1)
    }
}

/// A complete result from one command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Command name, for example `port`.
    pub tool: String,
    /// Foundry version.
    pub version: String,
    /// ISO 8601 local timestamp.
    pub timestamp: String,
    /// What was scanned or ported.
    pub target: String,
    /// All findings.
    pub findings: Vec<Finding>,
    /// Extra facts: SDP version, rule database version, duration.
    pub metadata: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct JsonEnvelope<'a> {
    tool: &'a str,
    version: &'a str,
    timestamp: &'a str,
    target: &'a str,
    result: JsonResult<'a>,
}

#[derive(Serialize)]
struct JsonResult<'a> {
    verdict: &'a str,
    summary: Summary,
    findings: &'a [Finding],
    metadata: &'a BTreeMap<String, String>,
}

/// Paths written by [`Report::write_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenReports {
    /// Markdown file path.
    pub markdown: PathBuf,
    /// HTML file path.
    pub html: PathBuf,
}

impl Report {
    /// Creates an empty report for `tool` and `target`.
    pub fn new(tool: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            timestamp: chrono::Local::now()
                .format("%Y-%m-%dT%H:%M:%S%:z")
                .to_string(),
            target: target.into(),
            findings: Vec::new(),
            metadata: BTreeMap::new(),
        }
    }

    /// Adds a finding.
    pub fn push(&mut self, finding: Finding) {
        self.findings.push(finding);
    }

    /// Adds metadata.
    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Counts by severity.
    pub fn summary(&self) -> Summary {
        Summary::from_findings(&self.findings)
    }

    /// Overall verdict.
    pub fn verdict(&self) -> Verdict {
        Verdict::from_summary(&self.summary())
    }

    /// Findings grouped by id, critical groups first.
    pub fn groups(&self) -> Vec<FindingGroup> {
        let mut order: Vec<String> = Vec::new();
        let mut groups: BTreeMap<String, FindingGroup> = BTreeMap::new();

        for finding in &self.findings {
            let location = match (&finding.file, finding.line) {
                (Some(file), Some(line)) => format!("{file}:{line}"),
                (Some(file), None) => file.clone(),
                _ => String::new(),
            };
            match groups.get_mut(&finding.id) {
                Some(group) => {
                    if finding.severity.rank() < group.severity.rank() {
                        group.severity = finding.severity;
                    }
                    if !location.is_empty() {
                        group.locations.push(location);
                    }
                }
                None => {
                    order.push(finding.id.clone());
                    let mut locations = Vec::new();
                    if !location.is_empty() {
                        locations.push(location);
                    }
                    groups.insert(
                        finding.id.clone(),
                        FindingGroup {
                            id: finding.id.clone(),
                            severity: finding.severity,
                            category: finding.category.clone(),
                            message: finding.message.clone(),
                            suggestion: finding.suggestion.clone(),
                            locations,
                        },
                    );
                }
            }
        }

        let mut out: Vec<FindingGroup> = order
            .into_iter()
            .filter_map(|id| groups.remove(&id))
            .collect();
        for group in &mut out {
            group.locations.sort();
            group.locations.dedup();
        }
        out.sort_by(|a, b| {
            a.severity
                .rank()
                .cmp(&b.severity.rank())
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// JSON envelope on stdout for CI.
    pub fn to_json(&self) -> String {
        let envelope = JsonEnvelope {
            tool: &self.tool,
            version: &self.version,
            timestamp: &self.timestamp,
            target: &self.target,
            result: JsonResult {
                verdict: self.verdict().as_str(),
                summary: self.summary(),
                findings: &self.findings,
                metadata: &self.metadata,
            },
        };
        serde_json::to_string_pretty(&envelope).expect("report serialises")
    }

    /// Terminal text. `color` adds ANSI escapes.
    pub fn render_human(&self, color: bool) -> String {
        self.render_human_verbose(color, false)
    }

    /// Terminal text; `verbose` expands every location in each group.
    ///
    /// Without it a group shows at most five locations and a count, which
    /// keeps long reports readable (spec 1.6.6).
    pub fn render_human_verbose(&self, color: bool, verbose: bool) -> String {
        let summary = self.summary();
        let verdict = self.verdict();
        let mut out = String::new();

        let heading = format!("{} — {}", self.tool, self.target);
        out.push_str(&bold(&heading, color));
        out.push('\n');
        out.push_str(&format!(
            "version {} · {}\n\n",
            self.version, self.timestamp
        ));

        let verdict_text = format!("Verdict: {verdict}");
        out.push_str(&paint_severity_text(&verdict_text, verdict, color));
        out.push_str(&format!("\n{}\n\n", verdict.next_step()));

        out.push_str(&format!(
            "{} critical · {} breaking · {} warning · {} info · {} pass · {} total\n",
            summary.critical,
            summary.breaking,
            summary.warning,
            summary.info,
            summary.pass,
            summary.total
        ));

        let groups = self.groups();
        if !groups.is_empty() {
            out.push_str("\nFindings\n");
            for group in &groups {
                let head = format!(
                    "{} [{}] {} ({})",
                    group.severity.icon(),
                    group.severity,
                    group.id,
                    if group.count() > 1 {
                        format!("{} files", group.count())
                    } else {
                        "1 file".to_string()
                    }
                );
                out.push_str(&paint(&head, group.severity.ansi(), color));
                out.push('\n');
                out.push_str(&format!("    {}\n", group.message));
                let shown = if verbose { group.locations.len() } else { 5 };
                for location in group.locations.iter().take(shown) {
                    out.push_str(&format!("      - {location}\n"));
                }
                if group.locations.len() > shown {
                    out.push_str(&format!(
                        "      ... and {} more (use --verbose or see the Markdown report)\n",
                        group.locations.len() - shown
                    ));
                }
                if let Some(suggestion) = &group.suggestion {
                    out.push_str(&format!("    fix: {suggestion}\n"));
                }
            }
        }

        if !self.metadata.is_empty() {
            out.push_str("\nDetails\n");
            for (key, value) in &self.metadata {
                out.push_str(&format!("    {key}: {value}\n"));
            }
        }

        out
    }

    /// Markdown report, suitable for GitHub and for HTML conversion.
    pub fn render_markdown(&self) -> String {
        let summary = self.summary();
        let verdict = self.verdict();
        let mut out = String::new();

        out.push_str(&format!("# {} — {}\n\n", self.tool, self.target));
        out.push_str(&format!(
            "Foundry {} · {}\n\n",
            self.version, self.timestamp
        ));
        out.push_str(&format!("**Verdict:** {verdict}\n\n"));
        out.push_str(&format!("_{}_\n\n", verdict.next_step()));

        out.push_str("| Severity | Count |\n|---|---|\n");
        out.push_str(&format!("| CRITICAL | {} |\n", summary.critical));
        out.push_str(&format!("| BREAKING | {} |\n", summary.breaking));
        out.push_str(&format!("| WARNING | {} |\n", summary.warning));
        out.push_str(&format!("| INFO | {} |\n", summary.info));
        out.push_str(&format!("| PASS | {} |\n", summary.pass));
        out.push_str(&format!("| **Total** | {} |\n\n", summary.total));

        out.push_str("## Findings\n\n");
        let groups = self.groups();
        if groups.is_empty() {
            out.push_str("_No findings._\n\n");
        }
        for group in &groups {
            out.push_str(&format!(
                "### {} — {} ({})\n\n",
                group.severity, group.id, group.category
            ));
            out.push_str(&format!("{}\n\n", group.message));
            if !group.locations.is_empty() {
                if group.locations.len() > 3 {
                    out.push_str("<details><summary>Affected locations</summary>\n\n");
                    for location in &group.locations {
                        out.push_str(&format!("- `{location}`\n"));
                    }
                    out.push_str("\n</details>\n\n");
                } else {
                    for location in &group.locations {
                        out.push_str(&format!("- `{location}`\n"));
                    }
                    out.push('\n');
                }
            }
            if let Some(suggestion) = &group.suggestion {
                out.push_str(&format!("**Fix:** {suggestion}\n\n"));
            }
        }

        if !self.metadata.is_empty() {
            out.push_str("## Appendix\n\n");
            for (key, value) in &self.metadata {
                out.push_str(&format!("- **{key}**: {value}\n"));
            }
            out.push('\n');
        }

        out
    }

    /// Self-contained HTML (inline CSS, no external assets).
    pub fn render_html(&self) -> String {
        let markdown = self.render_markdown();
        let mut body = String::new();
        let mut options = pulldown_cmark::Options::empty();
        options.insert(pulldown_cmark::Options::ENABLE_TABLES);
        pulldown_cmark::html::push_html(
            &mut body,
            pulldown_cmark::Parser::new_ext(&markdown, options),
        );

        format!(
            r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{tool} — {target}</title>
<style>
:root {{ color-scheme: light dark; }}
body {{ font-family: -apple-system, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
       max-width: 60rem; margin: 2rem auto; padding: 0 1rem; line-height: 1.55; }}
h1, h2, h3 {{ line-height: 1.25; }}
table {{ border-collapse: collapse; margin: 1rem 0; }}
th, td {{ border: 1px solid #8884; padding: 0.35rem 0.8rem; text-align: left; }}
code {{ background: #8881; padding: 0.1rem 0.3rem; border-radius: 4px; }}
details {{ margin: 0.5rem 0 1rem; }}
footer {{ margin-top: 3rem; font-size: 0.85rem; opacity: 0.7; }}
</style>
</head>
<body>
{body}
<footer>Generated by QNX Foundry {version}.</footer>
</body>
</html>
"#,
            tool = html_escape(&self.tool),
            target = html_escape(&self.target),
            body = body,
            version = html_escape(&self.version),
        )
    }

    /// Writes Markdown and HTML together and returns both paths.
    pub fn write_files(&self, dir: &Path) -> Result<WrittenReports> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("could not create report directory {}", dir.display()))?;
        let stamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
        let base = format!(
            "{}-{}-{}",
            sanitize_filename(&self.tool),
            sanitize_filename(&self.target),
            stamp
        );

        let markdown = dir.join(format!("{base}.md"));
        let html = dir.join(format!("{base}.html"));
        std::fs::write(&markdown, self.render_markdown())
            .with_context(|| format!("could not write {}", markdown.display()))?;
        std::fs::write(&html, self.render_html())
            .with_context(|| format!("could not write {}", html.display()))?;
        Ok(WrittenReports { markdown, html })
    }
}

fn paint(text: &str, code: &str, enabled: bool) -> String {
    if enabled {
        format!("{code}{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn bold(text: &str, enabled: bool) -> String {
    paint(text, "\x1b[1m", enabled)
}

fn paint_severity_text(text: &str, verdict: Verdict, enabled: bool) -> String {
    let code = match verdict {
        Verdict::Failed => "\x1b[1;31m",
        Verdict::ActionRequired => "\x1b[35m",
        Verdict::WarningsPresent => "\x1b[33m",
        Verdict::Clean => "\x1b[1;32m",
    };
    paint(text, code, enabled)
}

fn sanitize_filename(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "report".to_string()
    } else {
        cleaned
    }
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        let mut report = Report::new("port", "spdlog");
        report.push(
            Finding::new(
                "qnx-header-epoll",
                Severity::Critical,
                "header",
                "no sys/epoll.h",
            )
            .at("src/net.cpp", Some(12))
            .suggest("include qnxcompat/epoll.h"),
        );
        report.push(
            Finding::new(
                "qnx-header-epoll",
                Severity::Critical,
                "header",
                "no sys/epoll.h",
            )
            .at("src/net2.cpp", Some(40)),
        );
        report.push(Finding::new(
            "link-pthread",
            Severity::Warning,
            "link",
            "drop -lpthread",
        ));
        report.with_meta("qnx_sdp", "8.0")
    }

    #[test]
    fn verdict_follows_the_four_rules() {
        let mut report = Report::new("t", "x");
        assert_eq!(report.verdict(), Verdict::Clean);

        report.push(Finding::new("a", Severity::Info, "c", "m"));
        assert_eq!(report.verdict(), Verdict::Clean);

        report.push(Finding::new("b", Severity::Warning, "c", "m"));
        assert_eq!(report.verdict(), Verdict::WarningsPresent);

        report.push(Finding::new("c", Severity::Breaking, "c", "m"));
        assert_eq!(report.verdict(), Verdict::ActionRequired);

        report.push(Finding::new("d", Severity::Critical, "c", "m"));
        assert_eq!(report.verdict(), Verdict::Failed);
        assert!(report.verdict().is_failure());
    }

    #[test]
    fn summary_counts_each_severity() {
        let summary = sample().summary();
        assert_eq!(summary.critical, 2);
        assert_eq!(summary.warning, 1);
        assert_eq!(summary.total, 3);
    }

    #[test]
    fn groups_collapse_repeated_rules_and_collect_locations() {
        let groups = sample().groups();
        let epoll = groups.iter().find(|g| g.id == "qnx-header-epoll").unwrap();
        assert_eq!(epoll.count(), 2);
        assert_eq!(epoll.locations[0], "src/net.cpp:12");
        assert_eq!(epoll.severity, Severity::Critical);
        assert_eq!(groups[0].id, "qnx-header-epoll");
    }

    #[test]
    fn json_envelope_has_verdict_and_summary() {
        let json = sample().to_json();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["tool"], "port");
        assert_eq!(value["result"]["verdict"], "FAILED");
        assert_eq!(value["result"]["summary"]["critical"], 2);
        assert_eq!(value["result"]["findings"].as_array().unwrap().len(), 3);
        assert_eq!(value["result"]["metadata"]["qnx_sdp"], "8.0");
        // Schema keys every CI consumer can rely on.
        for key in ["tool", "version", "timestamp"] {
            assert!(value.get(key).is_some(), "missing top-level '{key}'");
        }
        for key in ["verdict", "summary", "findings", "metadata"] {
            assert!(value["result"].get(key).is_some(), "missing result.{key}");
        }
        assert!(value["result"]["verdict"].is_string());
    }

    #[test]
    fn human_output_shows_verdict_counts_and_fix() {
        let text = sample().render_human(false);
        assert!(text.contains("Verdict: FAILED"));
        assert!(text.contains("2 critical"));
        assert!(text.contains("qnx-header-epoll"));
        assert!(text.contains("fix: include qnxcompat/epoll.h"));
        assert!(!text.contains("\x1b["));
    }

    #[test]
    fn human_output_can_colour() {
        let text = sample().render_human(true);
        assert!(text.contains("\x1b["));
    }

    #[test]
    fn verbose_human_output_expands_every_location() {
        let mut report = Report::new("port", "demo");
        for i in 0..7 {
            report.push(
                Finding::new(
                    "qnx-header-epoll",
                    Severity::Warning,
                    "headers",
                    "epoll is missing",
                )
                .at(format!("src/f{i}.c"), Some(1)),
            );
        }

        let short = report.render_human(false);
        assert!(short.contains("... and 2 more"), "short: {short}");

        let long = report.render_human_verbose(false, true);
        for i in 0..7 {
            assert!(long.contains(&format!("src/f{i}.c")), "missing f{i}");
        }
        assert!(!long.contains("... and"));
    }

    #[test]
    fn markdown_has_tables_and_details_for_large_groups() {
        let mut report = Report::new("port", "big");
        for index in 0..5 {
            report.push(
                Finding::new(
                    "qnx-header-epoll",
                    Severity::Critical,
                    "header",
                    "no sys/epoll.h",
                )
                .at(format!("src/f{index}.c"), Some(1)),
            );
        }
        let md = report.render_markdown();
        assert!(md.contains("| Severity | Count |"));
        assert!(md.contains("<details><summary>Affected locations</summary>"));
        assert!(md.contains("**Verdict:** FAILED"));
    }

    #[test]
    fn html_is_self_contained() {
        let html = sample().render_html();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<style>"));
        assert!(html.contains("<table>"));
        assert!(!html.contains("http://"));
        assert!(!html.contains("<link "));
    }

    #[test]
    fn write_files_writes_both_formats() {
        let dir = tempfile::tempdir().unwrap();
        let out = sample().write_files(dir.path()).unwrap();
        assert!(out.markdown.is_file());
        assert!(out.html.is_file());
        assert_eq!(
            out.markdown.extension().and_then(|e| e.to_str()),
            Some("md")
        );
        assert_eq!(out.html.extension().and_then(|e| e.to_str()), Some("html"));
        let text = std::fs::read_to_string(&out.markdown).unwrap();
        assert!(text.contains("# port — spdlog"));
    }

    #[test]
    fn filenames_are_sanitised() {
        assert_eq!(sanitize_filename("a/b c"), "a-b-c");
        assert_eq!(sanitize_filename(""), "report");
    }

    #[test]
    fn empty_report_renders_cleanly() {
        let report = Report::new("analyze", "logs");
        assert_eq!(report.verdict(), Verdict::Clean);
        assert!(report.render_markdown().contains("_No findings._"));
        assert!(report.render_human(false).contains("Verdict: CLEAN"));
    }
}
