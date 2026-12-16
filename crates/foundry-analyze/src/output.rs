//! §7.1.5 renderers: terminal / markdown / html / json.
//! Patterns mirror foundry-migrate (context windows, fix-hints,
//! pulldown-cmark HTML wrap, hand-rolled JSON).

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::abt::LintSeverity;
use crate::capabilities::CapabilitiesDb;
use crate::report::{CapStatus, LintReport};
use crate::rules::{Finding, RuleCategory};

#[derive(Default)]
pub struct RenderOptions {
    /// Wrap severity tokens in ANSI codes (TTY only).
    pub color: bool,
    /// Show fix_snippet before/after blocks.
    pub fix_hints: bool,
}

const COND_QUALIFIER: &str = "(conditional branch — may not apply at build time)";

fn sev_glyph(s: LintSeverity) -> &'static str {
    match s {
        LintSeverity::Error => "🔴",
        LintSeverity::Warning => "🟡",
        LintSeverity::Info => "🔵",
    }
}

fn sev_token(s: LintSeverity, color: bool) -> String {
    let word = s.as_str();
    if color {
        let code = match s {
            LintSeverity::Error => "31",
            LintSeverity::Warning => "33",
            LintSeverity::Info => "36",
        };
        format!("\x1b[{code}m{word}\x1b[0m")
    } else {
        word.to_string()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {many}")
    }
}

/// "3 errors, 1 warning, 2 infos" (zero categories omitted).
fn counts_phrase(report: &LintReport) -> String {
    let (e, w, i) = report.counts();
    let mut parts = Vec::new();
    if e > 0 {
        parts.push(plural(e, "error", "errors"));
    }
    if w > 0 {
        parts.push(plural(w, "warning", "warnings"));
    }
    if i > 0 {
        parts.push(plural(i, "info", "infos"));
    }
    if parts.is_empty() {
        "no findings".to_string()
    } else {
        parts.join(", ")
    }
}

/// ±3 source lines around `line` (1-based), clamped.
fn context_window(sources: &HashMap<String, String>, file: &str, line: u32) -> Vec<(u32, String)> {
    let src = match sources.get(file) {
        Some(s) => s,
        None => return Vec::new(),
    };
    let lines: Vec<&str> = src.lines().collect();
    if lines.is_empty() || line == 0 || (line as usize) > lines.len() + 3 {
        return Vec::new();
    }
    let center = (line as usize).saturating_sub(1);
    let start = center.saturating_sub(3);
    let end = usize::min(lines.len(), center + 4);
    (start..end)
        .map(|idx| ((idx + 1) as u32, lines[idx].to_string()))
        .collect()
}

fn grouped_findings(report: &LintReport) -> Vec<(RuleCategory, Vec<&Finding>)> {
    RuleCategory::ALL
        .iter()
        .filter_map(|cat| {
            let items: Vec<&Finding> = report
                .findings
                .iter()
                .filter(|f| f.category() == *cat)
                .collect();
            if items.is_empty() {
                None
            } else {
                Some((*cat, items))
            }
        })
        .collect()
}

fn append_context(out: &mut String, report: &LintReport, f: &Finding, indent: &str, marker: &str) {
    let window = context_window(&report.sources, &f.file, f.physical_line);
    if window.is_empty() {
        return;
    }
    let width = window.last().map(|(n, _)| n.to_string().len()).unwrap_or(1);
    out.push_str(&format!("{indent}context:\n"));
    for (no, text) in &window {
        let arrow = if *no == f.physical_line { marker } else { " " };
        out.push_str(&format!("{indent}{arrow}{no:>width$}| {text}\n"));
    }
}

fn append_fix(out: &mut String, f: &Finding, indent: &str) {
    if let Some(fix) = &f.fix_snippet {
        out.push_str(&format!("{indent}Fix (before/after):\n"));
        for line in fix.lines() {
            out.push_str(&format!("{indent}  {line}\n"));
        }
    }
}

// ---------------------------------------------------------------- terminal

pub fn render_terminal(report: &LintReport, db: &CapabilitiesDb, opts: &RenderOptions) -> String {
    let mut out = String::new();
    let bold = |s: &str| {
        if opts.color {
            format!("\x1b[1m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    };
    let _ = writeln!(
        out,
        "{}",
        bold(&format!("Buildfile lint: {}", report.buildfile))
    );
    if report.include_chain.len() > 1 {
        let _ = writeln!(out, "Includes: {}", report.include_chain.join(" → "));
    }
    let _ = writeln!(
        out,
        "Logical lines parsed: {} · Parse errors: {} · Services profile: {}",
        report.logical_lines,
        report.parse_errors.len(),
        report.services_profile.as_str()
    );

    // 1. Summary
    let verdict = report.verdict();
    let _ = writeln!(out, "\n{}", bold("1. SUMMARY"));
    // §7.3 shared verdict display (same styling helper as logs).
    let styled_label = if opts.color {
        format!(
            "\x1b[1m\x1b[{}m{}\x1b[0m",
            crate::report::verdict_ansi_code(verdict.label()),
            verdict.label()
        )
    } else {
        verdict.label().to_string()
    };
    let _ = writeln!(
        out,
        "{} Verdict: {} ({})",
        verdict.glyph(),
        styled_label,
        counts_phrase(report)
    );

    // 2. Parse errors
    let _ = writeln!(
        out,
        "\n{}",
        bold(&format!("2. PARSE ERRORS ({})", report.parse_errors.len()))
    );
    if report.parse_errors.is_empty() {
        let _ = writeln!(out, "   (none)");
    }
    for e in &report.parse_errors {
        let _ = writeln!(
            out,
            "   🔴 {}:{} — expected {}, found {}",
            e.file, e.physical_line, e.expected, e.found
        );
        let _ = writeln!(out, "      {}", e.raw);
    }

    // 3. Findings by category
    let _ = writeln!(
        out,
        "\n{}",
        bold(&format!("3. FINDINGS ({})", report.findings.len()))
    );
    let groups = grouped_findings(report);
    if groups.is_empty() {
        let _ = writeln!(out, "   (none)");
    }
    for (cat, items) in &groups {
        let _ = writeln!(out, "\n   ── {} · {} ──", cat.code(), cat.display_name());
        let _ = writeln!(out, "   {}", cat.context());
        for f in items {
            let qual = if f.conditional {
                format!(" {COND_QUALIFIER}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "   {} {} {} {}:{} (physical {}, logical {}) — `{}`{}",
                sev_glyph(f.severity),
                sev_token(f.severity, opts.color),
                f.rule_id,
                f.file,
                f.physical_line,
                f.physical_line,
                f.logical_line,
                f.matched_text,
                qual
            );
            let _ = writeln!(out, "      {}", f.description);
            if !f.impact.is_empty() {
                let _ = writeln!(out, "      Impact: {}", f.impact);
            }
            if !f.suggestion.is_empty() {
                let _ = writeln!(out, "      Suggestion: {}", f.suggestion);
            }
            if opts.fix_hints {
                append_fix(&mut out, f, "      ");
            }
            append_context(&mut out, report, f, "      ", ">");
        }
    }

    // 4. Capability summary
    let rows = report.capability_rows(db);
    let _ = writeln!(out, "\n{}", bold("4. CAPABILITY SUMMARY"));
    if rows.is_empty() {
        let _ = writeln!(out, "   (no started services)");
    }
    let width = rows.iter().map(|r| r.executable.len()).max().unwrap_or(0);
    for r in &rows {
        match r.status {
            CapStatus::Ok => {
                if r.declared.is_empty() {
                    let _ = writeln!(out, "   ✅ {:<width$}  ok", r.executable);
                } else {
                    let _ = writeln!(
                        out,
                        "   ✅ {:<width$}  ok — declared: {}",
                        r.executable,
                        r.declared.join(", ")
                    );
                }
            }
            CapStatus::Missing => {
                let _ = writeln!(
                    out,
                    "   🔴 {:<width$}  missing: {} (required: {})",
                    r.executable,
                    r.missing.join(", "),
                    r.required.join(", ")
                );
            }
            CapStatus::Unknown => {
                let _ = writeln!(
                    out,
                    "   ⚪ {:<width$}  (not in capabilities database)",
                    r.executable,
                    width = width
                );
            }
        }
    }

    // 5. Startup order
    let flags = report.ordering_flags();
    let _ = writeln!(out, "\n{}", bold("5. SERVICE STARTUP ORDER"));
    let invocations = report.root.script_invocations(true);
    if invocations.is_empty() {
        let _ = writeln!(out, "   (no +script services)");
    }
    for (i, inv) in invocations.iter().enumerate() {
        let mut line = format!("   {}. {}", i + 1, inv.raw.trim());
        if let Some(rules) = flags.get(&(inv.meta.file.clone(), inv.meta.physical_line)) {
            line.push_str(&format!("   ⚠ flagged by {}", rules.join(", ")));
        }
        let _ = writeln!(out, "{line}");
    }
    out
}

// ---------------------------------------------------------------- markdown

pub fn render_markdown(report: &LintReport, db: &CapabilitiesDb, opts: &RenderOptions) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Buildfile lint: `{}`", report.buildfile);
    if report.include_chain.len() > 1 {
        let _ = writeln!(out, "\n**Includes:** {}", report.include_chain.join(" → "));
    }
    let _ = writeln!(
        out,
        "\n**Services profile:** {} · **Logical lines parsed:** {} · **Parse errors:** {}",
        report.services_profile.as_str(),
        report.logical_lines,
        report.parse_errors.len()
    );

    // 1. Summary
    let verdict = report.verdict();
    let _ = writeln!(out, "\n## 1. Summary\n");
    let _ = writeln!(
        out,
        "**Verdict:** {} {} ({})",
        verdict.glyph(),
        verdict.label(),
        counts_phrase(report)
    );

    // 2. Parse errors
    let _ = writeln!(
        out,
        "\n## 2. Parse errors ({})\n",
        report.parse_errors.len()
    );
    if report.parse_errors.is_empty() {
        let _ = writeln!(out, "_None._");
    }
    for e in &report.parse_errors {
        let _ = writeln!(
            out,
            "- 🔴 `{}:{}` — expected {}, found {}",
            e.file, e.physical_line, e.expected, e.found
        );
        let _ = writeln!(out, "  ```\n  {}\n  ```", e.raw);
    }

    // 3. Findings
    let _ = writeln!(out, "\n## 3. Findings ({})\n", report.findings.len());
    let groups = grouped_findings(report);
    if groups.is_empty() {
        let _ = writeln!(out, "_None._");
    }
    for (cat, items) in &groups {
        let _ = writeln!(out, "### {} — {}\n", cat.code(), cat.display_name());
        let _ = writeln!(out, "_{}_\n", cat.context());
        for f in items {
            let qual = if f.conditional {
                format!(" {COND_QUALIFIER}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "- {} **{}** `{}:{}` (physical {}, logical {}) — `{}`{}",
                sev_glyph(f.severity),
                f.severity.as_str(),
                f.rule_id,
                f.file,
                f.physical_line,
                f.logical_line,
                f.matched_text,
                qual
            );
            let _ = writeln!(out, "  - {}", f.description);
            if !f.impact.is_empty() {
                let _ = writeln!(out, "  - Impact: {}", f.impact);
            }
            if !f.suggestion.is_empty() {
                let _ = writeln!(out, "  - Suggestion: {}", f.suggestion);
            }
            if opts.fix_hints {
                if let Some(fix) = &f.fix_snippet {
                    let _ = writeln!(
                        out,
                        "  - Fix (before/after):\n\n    ```\n    {}\n    ```",
                        fix.replace('\n', "\n    ")
                    );
                }
            }
            let window = context_window(&report.sources, &f.file, f.physical_line);
            if !window.is_empty() {
                let width = window.last().map(|(n, _)| n.to_string().len()).unwrap_or(1);
                let mut block = String::new();
                for (no, text) in &window {
                    let arrow = if *no == f.physical_line { ">" } else { " " };
                    block.push_str(&format!("{arrow}{no:>width$}| {text}\n"));
                }
                let _ = writeln!(
                    out,
                    "  - Context:\n\n    ```\n{}\n    ```",
                    block.trim_end().replace('\n', "\n    ")
                );
            }
        }
        let _ = writeln!(out);
    }

    // 4. Capability summary
    let rows = report.capability_rows(db);
    let _ = writeln!(out, "## 4. Capability summary\n");
    if rows.is_empty() {
        let _ = writeln!(out, "_No started services._");
    } else {
        let _ = writeln!(
            out,
            "| Executable | Status | Required | Declared | Missing |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|");
        for r in &rows {
            let _ = writeln!(
                out,
                "| {} | {} {} | {} | {} | {} |",
                r.executable,
                r.status.glyph(),
                r.status.label(),
                r.required.join(", "),
                r.declared.join(", "),
                r.missing.join(", ")
            );
        }
    }

    // 5. Startup order
    let flags = report.ordering_flags();
    let _ = writeln!(out, "\n## 5. Service startup order\n");
    let invocations = report.root.script_invocations(true);
    if invocations.is_empty() {
        let _ = writeln!(out, "_No +script services._");
    }
    for (i, inv) in invocations.iter().enumerate() {
        let mut line = format!("{}. `{}`", i + 1, inv.raw.trim());
        if let Some(rules) = flags.get(&(inv.meta.file.clone(), inv.meta.physical_line)) {
            line.push_str(&format!(" — ⚠ flagged by {}", rules.join(", ")));
        }
        let _ = writeln!(out, "{line}");
    }
    out
}

// --------------------------------------------------------------------- html

pub fn render_html(report: &LintReport, db: &CapabilitiesDb, opts: &RenderOptions) -> String {
    let markdown = render_markdown(report, db, opts);
    let mut body = String::new();
    let options = pulldown_cmark::Options::ENABLE_TABLES;
    pulldown_cmark::html::push_html(
        &mut body,
        pulldown_cmark::Parser::new_ext(&markdown, options),
    );
    // §7.3/DoD: collapsible <details> around finding-category groups.
    let body = crate::log_output::wrap_h3_details(&body);
    let verdict = report.verdict();
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Buildfile lint — {}</title>\n<style>{}</style>\n</head>\n<body>\n<header><h1>Buildfile lint</h1><p>{} {} — {}</p></header>\n<main>\n{}\n</main>\n</body>\n</html>\n",
        html_escape(&report.buildfile),
        HTML_CSS,
        verdict.glyph(),
        verdict.label(),
        html_escape(&counts_phrase(report)),
        body
    )
}

const HTML_CSS: &str = "body{font-family:system-ui,sans-serif;margin:2em auto;max-width:60em;padding:0 1em;color:#1a1a1a;line-height:1.5}header{border-bottom:2px solid #333;padding-bottom:.5em}table{border-collapse:collapse;margin:1em 0}th,td{border:1px solid #999;padding:.3em .6em;text-align:left}code{background:#f0f0f0;padding:.1em .3em;border-radius:3px}pre{background:#f6f6f6;padding:.6em;overflow-x:auto}pre code{background:none}h2{margin-top:1.6em}details{margin:.6em 0}summary{cursor:pointer;font-weight:600}";

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

// --------------------------------------------------------------------- json

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn jstr(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

fn jstr_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| jstr(s)).collect();
    format!("[{}]", inner.join(", "))
}

pub fn render_json(report: &LintReport, db: &CapabilitiesDb) -> String {
    let mut out = String::new();
    let verdict = report.verdict();
    let (e, w, i) = report.counts();
    out.push_str("{\n");
    let _ = writeln!(out, "  \"tool\": \"foundry-analyze buildfile\",");
    let _ = writeln!(
        out,
        "  \"tool_id\": \"{}\",",
        crate::report::TOOL_ID_BUILDFILE
    );
    let _ = writeln!(out, "  \"schema_version\": 1,");
    let _ = writeln!(out, "  \"buildfile\": {},", jstr(&report.buildfile));
    let _ = writeln!(
        out,
        "  \"include_chain\": {},",
        jstr_list(&report.include_chain)
    );
    let _ = writeln!(out, "  \"logical_lines\": {},", report.logical_lines);
    let _ = writeln!(
        out,
        "  \"services_profile\": {},",
        jstr(report.services_profile.as_str())
    );
    let _ = writeln!(out, "  \"verdict\": {},", jstr(verdict.label()));
    let _ = writeln!(
        out,
        "  \"summary\": {{\"buildfile\": {}, \"includes\": {}, \"logical_lines\": {}, \"parse_errors\": {}, \"services_profile\": {}}},",
        jstr(&report.buildfile),
        report.include_chain.len(),
        report.logical_lines,
        report.parse_errors.len(),
        jstr(report.services_profile.as_str())
    );
    let _ = writeln!(
        out,
        "  \"counts\": {{\"errors\": {e}, \"warnings\": {w}, \"infos\": {i}}},"
    );

    // parse errors
    out.push_str("  \"parse_errors\": [");
    for (idx, e) in report.parse_errors.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        let _ = write!(
            out,
            "    {{\"file\": {}, \"physical_line\": {}, \"raw\": {}, \"expected\": {}, \"found\": {}}}",
            jstr(&e.file),
            e.physical_line,
            jstr(&e.raw),
            jstr(&e.expected),
            jstr(&e.found)
        );
    }
    if !report.parse_errors.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n");

    // findings
    out.push_str("  \"findings\": [");
    for (idx, f) in report.findings.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        let fix = match &f.fix_snippet {
            Some(s) => jstr(s),
            None => "null".to_string(),
        };
        let _ = write!(
            out,
            "    {{\"rule_id\": {}, \"severity\": {}, \"category\": {}, \"file\": {}, \"physical_line\": {}, \"logical_line\": {}, \"node_kind\": {}, \"matched_text\": {}, \"description\": {}, \"impact\": {}, \"suggestion\": {}, \"fix_snippet\": {}, \"conditional\": {}}}",
            jstr(f.rule_id),
            jstr(f.severity.as_str()),
            jstr(f.category().code()),
            jstr(&f.file),
            f.physical_line,
            f.logical_line,
            jstr(f.node_kind),
            jstr(&f.matched_text),
            jstr(&f.description),
            jstr(&f.impact),
            jstr(&f.suggestion),
            fix,
            f.conditional
        );
    }
    if !report.findings.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n");

    // capabilities
    let rows = report.capability_rows(db);
    out.push_str("  \"capabilities\": [");
    for (idx, r) in rows.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        let _ = write!(
            out,
            "    {{\"executable\": {}, \"status\": {}, \"required\": {}, \"declared\": {}, \"missing\": {}, \"file\": {}, \"physical_line\": {}}}",
            jstr(&r.executable),
            jstr(r.status.label()),
            jstr_list(&r.required),
            jstr_list(&r.declared),
            jstr_list(&r.missing),
            jstr(&r.file),
            r.physical_line
        );
    }
    if !rows.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n");

    // startup order
    let flags = report.ordering_flags();
    let invocations = report.root.script_invocations(true);
    out.push_str("  \"startup_order\": [");
    for (idx, inv) in invocations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        let flagged: Vec<String> = flags
            .get(&(inv.meta.file.clone(), inv.meta.physical_line))
            .map(|v| v.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default();
        let _ = write!(
            out,
            "    {{\"index\": {}, \"executable\": {}, \"args\": {}, \"file\": {}, \"physical_line\": {}, \"background\": {}, \"flagged_by\": {}}}",
            idx + 1,
            jstr(&inv.exe),
            jstr_list(&inv.args),
            jstr(&inv.meta.file),
            inv.meta.physical_line,
            inv.background,
            jstr_list(&flagged)
        );
    }
    if !invocations.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::run_rules;
    use crate::parser::parse_buildfile;
    use crate::rules::{RuleContext, ServicesProfile};
    use std::fs;

    fn sample_report() -> LintReport {
        // DEP-001 in a conditional else-branch + SEC-002 io-sock.
        let src = "\
[image]\n${QNX_TARGET}/usr/bin/io-sock\n\
%define HAVE_NET\n\
%ifdef HAVE_NET\n\
[+script]\nslogger2 -b 1k\n\
%else\n\
slogger &\n\
%endif\n";
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("sample.buildfile");
        fs::write(&p, src).unwrap();
        let outcome = parse_buildfile(&p).unwrap();
        let db = CapabilitiesDb::builtin();
        let mut ctx = RuleContext::new(ServicesProfile::Standard, p.display().to_string());
        ctx.qnx_target = None;
        ctx.arch = None;
        let findings = run_rules(&outcome.root, &db, &ctx);
        LintReport::new(outcome, findings, ServicesProfile::Standard)
    }

    #[test]
    fn terminal_has_five_sections_and_conditional_qualifier() {
        let report = sample_report();
        let db = CapabilitiesDb::builtin();
        let text = render_terminal(&report, &db, &RenderOptions::default());
        for marker in [
            "1. SUMMARY",
            "2. PARSE ERRORS",
            "3. FINDINGS",
            "4. CAPABILITY SUMMARY",
            "5. SERVICE STARTUP ORDER",
        ] {
            assert!(text.contains(marker), "missing {marker}:\n{text}");
        }
        assert!(text.contains("BF-DEP-001"), "{text}");
        assert!(text.contains(COND_QUALIFIER), "{text}");
        assert!(text.contains("🔴 slogger2"), "{text}");
        assert!(text.contains(">2|"), "context window present:\n{text}");
    }

    #[test]
    fn fix_hints_gate_before_after() {
        let report = sample_report();
        let db = CapabilitiesDb::builtin();
        let off = render_terminal(&report, &db, &RenderOptions::default());
        assert!(!off.contains("Fix (before/after)"), "{off}");
        let on = render_terminal(
            &report,
            &db,
            &RenderOptions {
                color: false,
                fix_hints: true,
            },
        );
        assert!(on.contains("Fix (before/after)"), "{on}");
        assert!(on.contains("+abilities="), "{on}");
    }

    #[test]
    fn markdown_html_json_shapes() {
        let report = sample_report();
        let db = CapabilitiesDb::builtin();
        let opts = RenderOptions::default();

        let md = render_markdown(&report, &db, &opts);
        assert!(md.contains("## 4. Capability summary"), "{md}");
        assert!(md.contains("| Executable | Status |"), "{md}");
        assert!(md.contains("🔴 missing"), "{md}");

        let html = render_html(&report, &db, &opts);
        assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
        assert!(html.contains("<table"), "{html}");
        assert!(
            html.contains("<details open>"),
            "collapsible groups:\n{html}"
        );
        assert!(html.contains("Capability summary"), "{html}");
        assert!(
            !html.contains("http://") && !html.contains("https://"),
            "self-contained:\n{html}"
        );

        let json = render_json(&report, &db);
        assert!(json.contains("\"verdict\": \"UNSAFE\""), "{json}");
        assert!(json.contains("\"rule_id\": \"BF-DEP-001\""), "{json}");
        assert!(json.contains("\"conditional\": true"), "{json}");
        assert!(json.contains("\"category\": \"DEP\""), "{json}");
        assert!(json.contains("\"startup_order\""), "{json}");
    }

    #[test]
    fn ansi_only_when_color_enabled() {
        let report = sample_report();
        let db = CapabilitiesDb::builtin();
        let plain = render_terminal(&report, &db, &RenderOptions::default());
        assert!(!plain.contains("\x1b["), "no ANSI without color");
        let colored = render_terminal(
            &report,
            &db,
            &RenderOptions {
                color: true,
                fix_hints: false,
            },
        );
        assert!(colored.contains("\x1b["), "ANSI expected:\n{colored:?}");
    }
}
