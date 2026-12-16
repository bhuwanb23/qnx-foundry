//! Basic output rendering (terminal + JSON).
//!
//! This is the §6.0-subset renderer: plain terminal text and a
//! straightforward JSON serialization. The full §6.7 terminal
//! design (box drawing, context windows, ANSI) and §6.10
//! renderers (Markdown/HTML) plus the finalized §6.8 JSON schema
//! land in the follow-up plan; the field names here already
//! follow §6.8 so the later schema is an evolution, not a break.

use std::collections::HashMap;

use crate::scan::ScanReport;
use crate::types::{Category, Finding, Pattern, Severity};

fn visible<'a>(report: &'a ScanReport, min_severity: Severity) -> Vec<&'a Finding> {
    report
        .findings
        .iter()
        .filter(|f| f.severity.rank() >= min_severity.rank())
        .collect()
}

fn pattern_text<'a>(patterns: &'a [Pattern], id: &str) -> Option<&'a Pattern> {
    patterns.iter().find(|p| p.id == id)
}

fn counts(findings: &[&Finding]) -> (usize, usize, usize) {
    let mut b = 0;
    let mut w = 0;
    let mut i = 0;
    for f in findings {
        match f.severity {
            Severity::Breaking => b += 1,
            Severity::Warning => w += 1,
            Severity::Info => i += 1,
        }
    }
    (b, w, i)
}

/// Plain-text terminal report: summary counts, per-category
/// breakdown, then findings grouped by severity.
pub fn render_terminal(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
) -> String {
    let visible = visible(report, min_severity);
    let (b, w, i) = counts(&visible);
    let mut out = String::new();
    out.push_str(&format!("QNX Migration Scan: {}\n", report.root));
    let class_bits: Vec<String> = report
        .stats
        .files_by_class
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| format!("{}: {n}", c.label()))
        .collect();
    out.push_str(&format!(
        "Files scanned: {} ({})  Lines: {}  Duration: {}ms (est. {}ms)\n\n",
        report.stats.total_files(),
        class_bits.join(", "),
        report.stats.total_lines,
        report.duration_ms,
        report.stats.estimated_ms
    ));
    out.push_str(&format!(
        "BREAKING: {b}  WARNING: {w}  INFO: {i}  Total: {}\n\n",
        visible.len()
    ));
    out.push_str("By category:\n");
    for cat in Category::ALL {
        let cb = visible.iter().filter(|f| f.category == cat && f.severity == Severity::Breaking).count();
        let cw = visible.iter().filter(|f| f.category == cat && f.severity == Severity::Warning).count();
        let ci = visible.iter().filter(|f| f.category == cat && f.severity == Severity::Info).count();
        if cb + cw + ci > 0 {
            out.push_str(&format!(
                "  {:28} BREAKING {cb}  WARNING {cw}  INFO {ci}\n",
                cat.display_name()
            ));
        }
    }
    out.push('\n');
    // Severity sections in rank order; findings within keep the
    // deterministic (file, line) order from dedup.
    for sev in [Severity::Breaking, Severity::Warning, Severity::Info] {
        let section: Vec<&&Finding> = visible.iter().filter(|f| f.severity == sev).collect();
        if section.is_empty() {
            continue;
        }
        out.push_str(&format!("=== {} ({}) ===\n", sev.label(), section.len()));
        for f in section {
            let pat = pattern_text(patterns, &f.pattern_id);
            out.push_str(&format!(
                "{} [{}] {}:{}:{} — {}\n",
                sev.label(),
                f.pattern_id,
                f.file,
                f.line,
                f.col,
                pat.map(|p| p.short_description).unwrap_or("")
            ));
            out.push_str(&format!("  Matched: {}\n", f.matched_text));
            if let Some(p) = pat {
                out.push_str(&format!("  Impact: {}\n", p.impact_statement));
                out.push_str(&format!("  Replacement: {}\n", p.replacement_strategy));
            }
            if f.header_cascade_count > 1 {
                out.push_str(&format!(
                    "  Note: this header is included by {} source files — fixing here resolves all instances.\n",
                    f.header_cascade_count
                ));
            }
            if !f.co_located_patterns.is_empty() {
                out.push_str(&format!(
                    "  Also matched here: {}\n",
                    f.co_located_patterns.join(", ")
                ));
            }
        }
        out.push('\n');
    }
    out
}

/// JSON report (basic shape; finalized in §6.8).
pub fn render_json(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
) -> String {
    let visible = visible(report, min_severity);
    let (b, w, i) = counts(&visible);
    let by_category: HashMap<String, serde_json::Value> = Category::ALL
        .iter()
        .map(|cat| {
            let cb = visible.iter().filter(|f| f.category == *cat && f.severity == Severity::Breaking).count();
            let cw = visible.iter().filter(|f| f.category == *cat && f.severity == Severity::Warning).count();
            let ci = visible.iter().filter(|f| f.category == *cat && f.severity == Severity::Info).count();
            (
                cat.code().to_string(),
                serde_json::json!({"breaking": cb, "warning": cw, "info": ci}),
            )
        })
        .collect();
    let file_counts: HashMap<String, u32> = report
        .stats
        .files_by_class
        .iter()
        .map(|(c, n)| (c.label().to_string(), *n))
        .collect();
    let findings: Vec<serde_json::Value> = visible
        .iter()
        .map(|f| {
            let pat = pattern_text(patterns, &f.pattern_id);
            serde_json::json!({
                "id": f.pattern_id,
                "category": f.category.code(),
                "severity": f.severity.as_str(),
                "confidence": f.confidence.as_str(),
                "engine": f.engine.as_str(),
                "file": f.file,
                "line": f.line,
                "col": f.col,
                "matched_text": f.matched_text,
                "description": pat.map(|p| p.short_description).unwrap_or(""),
                "impact": pat.map(|p| p.impact_statement).unwrap_or(""),
                "replacement": pat.map(|p| p.replacement_strategy).unwrap_or(""),
                "node_kind": f.node_kind,
                "guard_context": f.guard_context.as_str(),
                "co_located_patterns": f.co_located_patterns,
                "header_cascade_count": f.header_cascade_count,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "scan_metadata": {
            "scan_root": report.root,
            "duration_ms": report.duration_ms,
            "estimated_ms": report.stats.estimated_ms,
            "file_counts": file_counts,
            "line_count": report.stats.total_lines,
        },
        "summary": {
            "breaking": b,
            "warning": w,
            "info": i,
            "total": visible.len(),
            "by_category": by_category,
        },
        "findings": findings,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::all_patterns;
    use crate::scan::{scan, ScanOptions};
    use std::fs;

    #[test]
    fn terminal_and_json_render_findings() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("drv.c"),
            "#include <sys/slog.h>\nvoid f(void){ slogf(1, \"x\"); }\n",
        )
        .unwrap();
        let report = scan(tmp.path(), &ScanOptions::default()).unwrap();
        let pats = all_patterns();
        let term = render_terminal(&report, &pats, Severity::Info);
        assert!(term.contains("MIGRATE-LOG-001"), "{term}");
        assert!(term.contains("BREAKING: 2"), "{term}");
        let json = render_json(&report, &pats, Severity::Info);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["summary"]["breaking"], 2);
        assert_eq!(parsed["findings"][0]["severity"], "BREAKING");
        // Severity filter: breaking-only hides nothing here, but
        // an info-level floor with min=Breaking drops INFO rows.
        let breaking_only = render_json(&report, &pats, Severity::Breaking);
        let parsed_b: serde_json::Value = serde_json::from_str(&breaking_only).unwrap();
        assert_eq!(parsed_b["summary"]["total"], 2);
    }
}
