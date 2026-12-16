//! Report rendering (§6.7 structure, §6.8 JSON schema, §6.10
//! format renderers).
//!
//! All formats share one five-section structure: (1) executive
//! summary with effort score/band/verdict, (2) BREAKING findings,
//! (3) WARNING findings, (4) INFO advisory notes, (5) migration
//! checklist. Terminal adds §6.6 confidence qualifiers, ±3-line
//! context windows and TTY-gated ANSI color; Markdown is
//! GitHub-flavored; HTML is the Markdown rendered through
//! pulldown-cmark and wrapped in a self-contained document.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::modifiers;
use crate::scan::ScanReport;
use crate::types::{
    effort_score, Category, Confidence, EffortBand, Finding, Pattern, Severity, Verdict,
};

/// Rendering switches shared by all formats.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderOptions {
    /// ANSI color (terminal only; CLI enables it on a TTY without
    /// `NO_COLOR`). Other formats never contain ANSI escapes.
    pub color: bool,
    /// Show before/after examples per finding (`--fix-hints`).
    pub fix_hints: bool,
    /// Show VERY_LOW findings (comment-region matches). Hidden by
    /// default per §6.6.
    pub include_comments: bool,
}

fn visible<'a>(
    report: &'a ScanReport,
    min_severity: Severity,
    include_comments: bool,
) -> Vec<&'a Finding> {
    report
        .findings
        .iter()
        .filter(|f| {
            f.severity.rank() >= min_severity.rank()
                && (include_comments || f.confidence != Confidence::VeryLow)
        })
        .collect()
}

fn pattern_text<'a>(patterns: &'a [Pattern], id: &str) -> Option<&'a Pattern> {
    patterns.iter().find(|p| p.id == id)
}

fn counts(findings: &[&Finding]) -> (usize, usize, usize) {
    let (mut b, mut w, mut i) = (0, 0, 0);
    for f in findings {
        match f.severity {
            Severity::Breaking => b += 1,
            Severity::Warning => w += 1,
            Severity::Info => i += 1,
        }
    }
    (b, w, i)
}

/// Visible severity counts `(breaking, warning, info)` — the
/// single source for verdict/effort/exit-code computation.
pub fn summary_counts(
    report: &ScanReport,
    min_severity: Severity,
    include_comments: bool,
) -> (u32, u32, u32) {
    let v = visible(report, min_severity, include_comments);
    let (b, w, i) = counts(&v);
    (b as u32, w as u32, i as u32)
}

fn verdict_of(b: u32, w: u32, i: u32) -> (Verdict, u32, EffortBand) {
    let score = effort_score(b, w);
    (Verdict::from_counts(b, w, i), score, EffortBand::from_score(score))
}

/// ±3-line context window around a finding: `(line_no, text,
/// is_matched_line)` triples. Empty when the source is unknown
/// (fabricated reports in tests).
fn context_window(report: &ScanReport, f: &Finding) -> Vec<(u32, String, bool)> {
    let Some(text) = report.sources.get(&f.file) else {
        return Vec::new();
    };
    let idx = (f.line.saturating_sub(1)) as usize;
    let start = idx.saturating_sub(3);
    let end = idx + 4; // exclusive
    text.lines()
        .enumerate()
        .filter(|(i, _)| *i >= start && *i < end)
        .map(|(i, l)| (i as u32 + 1, l.to_string(), i == idx))
        .collect()
}

/// §6.6 display qualifier for a finding, if any.
fn confidence_note(f: &Finding) -> Option<&'static str> {
    if f.review_required {
        Some("REVIEW REQUIRED — version-conditional code; verify applicability for SDP 8.0")
    } else if modifiers::is_guarded(f) {
        Some("(guarded — may already be handled)")
    } else if f.confidence == Confidence::Medium {
        Some("⚠️ confidence: medium — verify this is active code")
    } else {
        None
    }
}

/// One-line "why this category is BREAKING" context (§6.7 §2).
fn category_context(cat: Category) -> &'static str {
    match cat {
        Category::Net => {
            "io-pkt and related 7.x networking components do not exist in SDP 8.0 — the network stack will not start."
        }
        Category::Interrupt => {
            "The InterruptAttach synchronous interrupt model was removed; handlers must move to pulse-based delivery."
        }
        Category::Qnet => {
            "QNET was removed entirely in SDP 8.0; no /net namespace is mounted."
        }
        Category::Utilities => {
            "The named 7.x utility/service is absent or renamed in SDP 8.0."
        }
        Category::Libc => {
            "Library ABI/version references changed; the old names will not be found at build or run time."
        }
        Category::Procnto => {
            "The 7.x process-manager binary names and configurations changed for SDP 8.0."
        }
        Category::Logging => {
            "slogger1 APIs and headers do not exist in SDP 8.0; logging must move to slogger2."
        }
        Category::Audio => {
            "Legacy audio driver names and APIs changed between SDP versions."
        }
        Category::Drivers => {
            "The driver model was replaced (PCI server model); direct 7.x APIs do not link."
        }
        Category::Misc => {
            "These APIs changed behavior or were removed in SDP 8.0."
        }
    }
}

/// Engine display name per the §6.7 example block (`Engine: AST`).
fn engine_label(f: &Finding) -> &'static str {
    match f.engine {
        crate::types::Engine::A => "regex",
        crate::types::Engine::B => "AST",
    }
}

// ---------------------------------------------------------------------
// §6.7 Section 5 — migration checklist
// ---------------------------------------------------------------------

/// One deduplicated checklist action (§6.7 Section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChecklistItem {
    /// Owning category (INFO-review item maps to no category).
    pub category: Option<Category>,
    /// The single actionable statement.
    pub action: &'static str,
}

/// The deduplicated migration checklist: one item per
/// category-with-findings, in the §6.7 recommended migration
/// order (logging first), plus an INFO-review item when INFO
/// findings are visible. UTILITIES (absent from the spec's list)
/// slots after MISC; documented in the audit.
pub fn checklist_items(
    report: &ScanReport,
    min_severity: Severity,
    include_comments: bool,
) -> Vec<ChecklistItem> {
    let v = visible(report, min_severity, include_comments);
    let has = |cat: Category| v.iter().any(|f| f.category == cat);
    let has_info = v.iter().any(|f| f.severity == Severity::Info);
    // (category, action) in §6.7 migration order.
    let slots: [(Category, &str); 10] = [
        (
            Category::Logging,
            "Replace logging infrastructure (slogger1 → slogger2) — do this first because it affects every subsequent build and test cycle",
        ),
        (
            Category::Net,
            "Migrate the networking stack and drivers (io-pkt → io-sock)",
        ),
        (
            Category::Interrupt,
            "Replace all InterruptAttach() calls with InterruptAttachEvent() and restructure interrupt handler threads to use pulse-based delivery",
        ),
        (
            Category::Qnet,
            "Remove QNET distributed-computing usage — replace /net paths and Qnet APIs with sockets or explicit channels",
        ),
        (
            Category::Libc,
            "Update library version references (libc.so.5 → libc.so.6)",
        ),
        (
            Category::Procnto,
            "Update process manager configuration (procnto → procnto-smp-instr)",
        ),
        (
            Category::Drivers,
            "Update the driver model (PCI API rewrite — pci_server_connect / pci_device_find / pci_device_attach)",
        ),
        (
            Category::Audio,
            "Address audio driver changes (legacy deva/ado APIs)",
        ),
        (
            Category::Misc,
            "Address miscellaneous API behavioral changes",
        ),
        (
            Category::Utilities,
            "Replace removed utilities and services with their SDP 8.0 equivalents",
        ),
    ];
    let mut items: Vec<ChecklistItem> = slots
        .iter()
        .filter(|(cat, _)| has(*cat))
        .map(|(cat, action)| ChecklistItem {
            category: Some(*cat),
            action,
        })
        .collect();
    if has_info {
        items.push(ChecklistItem {
            category: None,
            action: "Review INFO-level advisory items",
        });
    }
    items
}

/// Render only §6.7 Section 5 (the `--checklist` view).
pub fn render_checklist(
    report: &ScanReport,
    min_severity: Severity,
    include_comments: bool,
) -> String {
    let mut out = String::from("=== Migration Checklist ===\n");
    let items = checklist_items(report, min_severity, include_comments);
    if items.is_empty() {
        out.push_str("(no action items — no visible findings)\n");
    }
    for item in items {
        out.push_str(&format!("- [ ] {}\n", item.action));
    }
    out
}

// ---------------------------------------------------------------------
// Hand-rolled ANSI (TTY-gated by the caller via RenderOptions.color;
// no owo-colors dependency — see audit deviation note)
// ---------------------------------------------------------------------

struct Paint {
    color: bool,
}

impl Paint {
    fn wrap(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    fn red(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    fn severity_colored(&self, sev: Severity) -> String {
        match sev {
            Severity::Breaking => self.red(sev.label()),
            Severity::Warning => self.wrap("33", sev.label()),
            Severity::Info => self.wrap("32", sev.label()),
        }
    }
    /// Highlight the first occurrence of `needle` in a context
    /// line (red, bold) when color is on.
    fn highlight(&self, line: &str, needle: &str) -> String {
        if !self.color || needle.is_empty() {
            return line.to_string();
        }
        match line.find(needle) {
            Some(pos) => format!(
                "{}{}{}{}",
                &line[..pos],
                self.wrap("1;31", needle),
                &line[pos + needle.len()..],
                ""
            ),
            None => line.to_string(),
        }
    }
}

// ---------------------------------------------------------------------
// Terminal renderer (§6.7 + §6.10)
// ---------------------------------------------------------------------

fn terminal_finding_block(
    out: &mut String,
    paint: &Paint,
    report: &ScanReport,
    patterns: &[Pattern],
    f: &Finding,
    opts: &RenderOptions,
) {
    let pat = pattern_text(patterns, &f.pattern_id);
    let desc = pat.map(|p| p.short_description).unwrap_or("");
    // LOW confidence: condensed format (§6.6 display rules).
    if f.confidence == Confidence::Low {
        out.push_str(&format!(
            "{} [{}] {}:{}:{} — {} (low confidence — may be documentation or path string)\n",
            paint.severity_colored(f.severity),
            f.pattern_id,
            f.file,
            f.line,
            f.col,
            desc
        ));
        out.push_str(&format!("  Matched: {}\n", f.matched_text));
        if let Some(p) = pat {
            out.push_str(&format!("  Replace: {}\n", p.replacement_strategy));
        }
        if let Some(note) = confidence_note(f) {
            out.push_str(&format!("  {note}\n"));
        }
        return;
    }
    let rule = "━".repeat(51);
    out.push_str(&format!("{}\n", paint.dim(&rule)));
    out.push_str(&format!(
        "{}  [{}]  {}\n",
        paint.severity_colored(f.severity),
        paint.bold(&f.pattern_id),
        desc
    ));
    out.push_str(&format!(
        "   Confidence: {}  │  Engine: {}  │  Category: {}\n",
        f.confidence.as_str(),
        engine_label(f),
        f.category.display_name()
    ));
    out.push_str(&format!("{}\n", paint.dim(&rule)));
    out.push_str(&format!(
        "   Location:  {}  line {}, col {}\n",
        f.file, f.line, f.col
    ));
    out.push_str(&format!("   Matched:   {}\n", f.matched_text));
    let window = context_window(report, f);
    if !window.is_empty() {
        out.push_str("   Context:\n");
        for (no, text, is_match) in &window {
            let shown = paint.highlight(text, &f.matched_text);
            if *is_match {
                out.push_str(&format!("  → {no:>2} │ {shown}\n"));
            } else {
                out.push_str(&format!("     {no:>2} │ {shown}\n"));
            }
        }
        out.push('\n');
    }
    if let Some(p) = pat {
        out.push_str(&format!("   Impact:    {}\n", p.impact_statement));
        if f.severity == Severity::Warning {
            // §6.7 §3: WARNINGs compile but misbehave. The
            // behavioral-change text reuses the pattern's impact
            // statement (documented mapping in the audit).
            out.push_str(&format!("   Behavior:  {}\n", p.impact_statement));
        }
        out.push_str(&format!("   Replace:   {}\n", p.replacement_strategy));
        if opts.fix_hints {
            out.push_str(&format!("   Before:    {}\n", p.before_example));
            out.push_str(&format!("   After:     {}\n", p.after_example));
        }
    }
    if f.header_cascade_count > 1 {
        out.push_str(&format!(
            "   Note: this header is included by {} source files — fixing here resolves all instances.\n",
            f.header_cascade_count
        ));
    }
    if !f.co_located_patterns.is_empty() {
        out.push_str(&format!(
            "   Also matched here: {}\n",
            f.co_located_patterns.join(", ")
        ));
    }
    if let Some(note) = confidence_note(f) {
        out.push_str(&format!("   {note}\n"));
    }
}

/// Full §6.7 five-section terminal report.
pub fn render_terminal(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
    opts: &RenderOptions,
) -> String {
    let paint = Paint { color: opts.color };
    let visible = visible(report, min_severity, opts.include_comments);
    let (b, w, i) = counts(&visible);
    let (verdict, score, band) =
        verdict_of(b as u32, w as u32, i as u32);
    let mut out = String::new();

    // --- Section 1: executive summary -----------------------------------
    out.push_str(&format!(
        "{}\n",
        paint.bold(&format!("QNX Migration Scan: {}", report.root))
    ));
    let class_bits: Vec<String> = report
        .stats
        .files_by_class
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| format!("{}: {n}", c.label()))
        .collect();
    out.push_str(&format!(
        "Files scanned: {} ({})  Lines: {}  Duration: {}ms (est. {}ms)\n",
        report.stats.total_files(),
        class_bits.join(", "),
        report.stats.total_lines,
        report.duration_ms,
        report.stats.estimated_ms
    ));
    out.push_str(&format!(
        "BREAKING: {b}  WARNING: {w}  INFO: {i}  Total: {}\n",
        visible.len()
    ));
    out.push_str(&format!(
        "Effort: {score} points — {}\n",
        band.label()
    ));
    out.push_str(&format!("Verdict: {}\n\n", paint.bold(verdict.label())));
    out.push_str("By category:\n");
    for cat in Category::ALL {
        let cb = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Breaking)
            .count();
        let cw = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Warning)
            .count();
        let ci = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Info)
            .count();
        out.push_str(&format!(
            "  {:28} BREAKING {cb}  WARNING {cw}  INFO {ci}\n",
            cat.display_name()
        ));
    }
    out.push('\n');

    // --- Sections 2/3: BREAKING / WARNING, grouped by category -------
    for sev in [Severity::Breaking, Severity::Warning] {
        let section: Vec<&Finding> = visible
            .iter()
            .filter(|f| f.severity == sev)
            .copied()
            .collect();
        if section.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "=== {} ({}) ===\n\n",
            paint.severity_colored(sev),
            section.len()
        ));
        for cat in Category::ALL {
            let group: Vec<&Finding> =
                section.iter().filter(|f| f.category == cat).copied().collect();
            if group.is_empty() {
                continue;
            }
            out.push_str(&format!("{}\n", paint.bold(cat.display_name())));
            out.push_str(&format!("{}\n\n", paint.dim(category_context(cat))));
            for f in group {
                terminal_finding_block(&mut out, &paint, report, patterns, f, opts);
            }
            out.push('\n');
        }
    }

    // --- Section 4: INFO advisory notes (condensed) -------------------
    let infos: Vec<&Finding> = visible
        .iter()
        .filter(|f| f.severity == Severity::Info)
        .copied()
        .collect();
    if !infos.is_empty() {
        out.push_str(&format!(
            "{}\n",
            paint.dim("── Advisory Notes ───────────────────────────────────────────────")
        ));
        out.push_str(
            "   These findings require no immediate action but are worth\n   noting before finalizing the SDP 8.0 migration.\n\n",
        );
        for f in infos {
            let desc = pattern_text(patterns, &f.pattern_id)
                .map(|p| p.short_description)
                .unwrap_or("");
            out.push_str(&format!(
                "{} [{}] {}:{}:{} — {}\n",
                paint.severity_colored(Severity::Info),
                f.pattern_id,
                f.file,
                f.line,
                f.col,
                desc
            ));
        }
        out.push('\n');
    }

    // --- Section 5: migration checklist -------------------------------
    out.push_str(&render_checklist(report, min_severity, opts.include_comments));
    out
}

// ---------------------------------------------------------------------
// Markdown renderer (§6.10)
// ---------------------------------------------------------------------

fn md_language(file: &str) -> &'static str {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".cpp")
        || lower.ends_with(".cc")
        || lower.ends_with(".cxx")
        || lower.ends_with(".hpp")
        || lower.ends_with(".hh")
    {
        "cpp"
    } else {
        "c"
    }
}

fn md_finding(
    out: &mut String,
    report: &ScanReport,
    patterns: &[Pattern],
    f: &Finding,
    opts: &RenderOptions,
) {
    let pat = pattern_text(patterns, &f.pattern_id);
    let desc = pat.map(|p| p.short_description).unwrap_or("");
    let sev = f.severity.label();
    if f.confidence == Confidence::Low {
        out.push_str(&format!(
            "- {} **[{}] {}:{}:{} — {}** (low confidence — may be documentation or path string)\n",
            sev, f.pattern_id, f.file, f.line, f.col, desc
        ));
        return;
    }
    out.push_str(&format!(
        "**{} [{}] {}** — Confidence: {} · Engine: {} · Category: {}\n\n",
        sev,
        f.pattern_id,
        desc,
        f.confidence.as_str(),
        engine_label(f),
        f.category.display_name()
    ));
    out.push_str(&format!(
        "- Location: `{}` line {}, col {}\n- Matched: `{}`\n",
        f.file, f.line, f.col, f.matched_text
    ));
    if let Some(note) = confidence_note(f) {
        out.push_str(&format!("- {note}\n"));
    }
    let window = context_window(report, f);
    if !window.is_empty() {
        out.push_str(&format!("\n```{}\n", md_language(&f.file)));
        for (no, text, is_match) in &window {
            if *is_match {
                out.push_str(&format!("→ {no} │ {text}\n"));
            } else {
                out.push_str(&format!("  {no} │ {text}\n"));
            }
        }
        out.push_str("```\n\n");
    }
    if let Some(p) = pat {
        out.push_str(&format!("> Impact: {}\n", p.impact_statement));
        if f.severity == Severity::Warning {
            out.push_str(&format!("> Behavior: {}\n", p.impact_statement));
        }
        out.push_str(&format!("> Replace: {}\n", p.replacement_strategy));
        if opts.fix_hints {
            out.push_str(&format!(
                "> Before: `{}`\n> After: `{}`\n",
                p.before_example, p.after_example
            ));
        }
    }
    if f.header_cascade_count > 1 {
        out.push_str(&format!(
            "> Note: this header is included by {} source files — fixing here resolves all instances.\n",
            f.header_cascade_count
        ));
    }
    if !f.co_located_patterns.is_empty() {
        out.push_str(&format!(
            "> Also matched here: {}\n",
            f.co_located_patterns.join(", ")
        ));
    }
    out.push('\n');
}

/// GitHub-flavored Markdown report (§6.10). Category groups in
/// BREAKING/WARNING are wrapped in raw `<details>` HTML (valid
/// GFM; also gives the HTML renderer's collapsible sections).
pub fn render_markdown(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
    opts: &RenderOptions,
) -> String {
    let visible = visible(report, min_severity, opts.include_comments);
    let (b, w, i) = counts(&visible);
    let (verdict, score, band) = verdict_of(b as u32, w as u32, i as u32);
    let mut out = String::new();
    out.push_str(&format!("# QNX Migration Scan: {}\n\n", report.root));
    let class_bits: Vec<String> = report
        .stats
        .files_by_class
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| format!("{}: {n}", c.label()))
        .collect();
    out.push_str(&format!(
        "- Files scanned: {} ({})\n- Lines analyzed: {}\n- Scan duration: {}ms\n\n",
        report.stats.total_files(),
        class_bits.join(", "),
        report.stats.total_lines,
        report.duration_ms
    ));
    out.push_str(&format!(
        "🔴 BREAKING: {b} · 🟡 WARNING: {w} · 🟢 INFO: {i} · Total: {}\n\n",
        visible.len()
    ));
    out.push_str("| Category | BREAKING | WARNING | INFO |\n|---|---:|---:|---:|\n");
    for cat in Category::ALL {
        let cb = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Breaking)
            .count();
        let cw = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Warning)
            .count();
        let ci = visible
            .iter()
            .filter(|f| f.category == cat && f.severity == Severity::Info)
            .count();
        out.push_str(&format!(
            "| {} | {cb} | {cw} | {ci} |\n",
            cat.display_name()
        ));
    }
    out.push_str(&format!(
        "\n**Effort score:** {score} — {}\n\n**Verdict: {}**\n",
        band.label(),
        verdict.label()
    ));

    for sev in [Severity::Breaking, Severity::Warning] {
        let section: Vec<&Finding> = visible
            .iter()
            .filter(|f| f.severity == sev)
            .copied()
            .collect();
        if section.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {} ({})\n", sev.label(), section.len()));
        for cat in Category::ALL {
            let group: Vec<&Finding> =
                section.iter().filter(|f| f.category == cat).copied().collect();
            if group.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "\n<details><summary>{} ({})</summary>\n\n{}\n\n",
                cat.display_name(),
                group.len(),
                category_context(cat)
            ));
            for f in group {
                md_finding(&mut out, report, patterns, f, opts);
            }
            out.push_str("</details>\n");
        }
    }

    let infos: Vec<&Finding> = visible
        .iter()
        .filter(|f| f.severity == Severity::Info)
        .copied()
        .collect();
    if !infos.is_empty() {
        out.push_str(&format!("\n## 🟢 Advisory Notes ({})\n\n", infos.len()));
        out.push_str(
            "These findings require no immediate action but are worth noting before finalizing the SDP 8.0 migration.\n\n",
        );
        for f in infos {
            let desc = pattern_text(patterns, &f.pattern_id)
                .map(|p| p.short_description)
                .unwrap_or("");
            out.push_str(&format!(
                "- 🟢 INFO **[{}] {}:{}:{}** — {}\n",
                f.pattern_id, f.file, f.line, f.col, desc
            ));
        }
    }

    let items = checklist_items(report, min_severity, opts.include_comments);
    out.push_str("\n## Migration Checklist\n\n");
    if items.is_empty() {
        out.push_str("(no action items — no visible findings)\n");
    }
    for item in items {
        out.push_str(&format!("- [ ] {}\n", item.action));
    }
    out
}

// ---------------------------------------------------------------------
// HTML renderer (§6.10): pulldown-cmark + self-contained wrapper
// ---------------------------------------------------------------------

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Wrap each finding's matched text in `<mark>` inside the
/// rendered `<code>` context block (§6.7: "the matched line's
/// matched text is wrapped in a `<mark>` element"). Operates on
/// the deterministic `→ {line} │ {text}` segment we generate;
/// first occurrence per finding wins.
fn inject_marks(html: &str, report: &ScanReport, findings: &[&Finding]) -> String {
    let mut out = html.to_string();
    for f in findings {
        if f.confidence == Confidence::Low || f.matched_text.is_empty() {
            continue;
        }
        let window = context_window(report, f);
        let Some((_, line_text, _)) = window.iter().find(|(_, _, m)| *m) else {
            continue;
        };
        let arrow = format!("→ {} │ {}", f.line, escape_html(line_text));
        let m = escape_html(&f.matched_text);
        if let Some(pos) = out.find(&arrow) {
            if let Some(rel) = out[pos..pos + arrow.len()].find(&m) {
                let at = pos + rel;
                out.insert_str(at + m.len(), "</mark>");
                out.insert_str(at, "<mark>");
            }
        }
    }
    out
}

/// Self-contained HTML report (§6.10): rendered from the
/// Markdown, wrapped with inline CSS and a sticky verdict
/// header. No external resources, no JavaScript.
pub fn render_html(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
    opts: &RenderOptions,
) -> String {
    let md = render_markdown(report, patterns, min_severity, opts);
    let mut body = String::new();
    let parser = pulldown_cmark::Parser::new(&md);
    pulldown_cmark::html::push_html(&mut body, parser);
    let visible = visible(report, min_severity, opts.include_comments);
    let (b, w, i) = counts(&visible);
    let (verdict, score, band) = verdict_of(b as u32, w as u32, i as u32);
    let body = inject_marks(&body, report, &visible);

    let mut doc = String::new();
    doc.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    doc.push_str(&format!(
        "<title>QNX Migration Scan — {}</title>\n",
        escape_html(&report.root)
    ));
    doc.push_str(
        "<style>\
         body{font-family:system-ui,Segoe UI,Helvetica,Arial,sans-serif;margin:0 auto;max-width:960px;padding:0 16px 48px;color:#1c1e21}\
         header.sticky{position:sticky;top:0;background:#24292f;color:#fff;padding:10px 16px;margin:0 -16px 16px;font-weight:600}\
         table{border-collapse:collapse;margin:12px 0}th,td{border:1px solid #d0d7de;padding:4px 10px;text-align:left}\
         pre{background:#f6f8fa;padding:10px 12px;overflow-x:auto;border-radius:6px}code{font-family:ui-monospace,Consolas,monospace}\
         details{margin:10px 0}summary{cursor:pointer;font-weight:600}blockquote{margin:8px 0;padding:4px 12px;border-left:4px solid #d0d7de;color:#57606a}\
         mark{background:#fff1a8;padding:0 1px}\
         </style>\n",
    );
    doc.push_str("</head>\n<body>\n");
    doc.push_str(&format!(
        "<header class=\"sticky\">{} — 🔴 {} · 🟡 {} · 🟢 {} · Effort {} ({})</header>\n<main>\n",
        escape_html(verdict.label()),
        b,
        w,
        i,
        score,
        escape_html(band.as_str())
    ));
    doc.push_str(&body);
    doc.push_str("\n</main>\n</body>\n</html>\n");
    doc
}

// ---------------------------------------------------------------------
// JSON renderer (§6.8 schema) + GitHub annotations
// ---------------------------------------------------------------------

/// ISO 8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`) for a Unix
/// epoch-second value (civil-from-days; no chrono dependency).
fn format_iso8601(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (h, m, s) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if mo <= 2 { y + 1 } else { y };
    format!("{year:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn iso8601_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_iso8601(secs)
}

/// Finalized §6.8 JSON schema. Field ordering in objects is
/// alphabetical (serde_json `Map` preserves insertion order for
/// the `json!` macro's BTreeMap-free Value — spelled out
/// explicitly below where it matters); enums are uppercase
/// strings; no ANSI codes anywhere.
pub fn render_json(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
    opts: &RenderOptions,
) -> String {
    let visible = visible(report, min_severity, opts.include_comments);
    let (b, w, i) = counts(&visible);
    let (verdict, score, band) = verdict_of(b as u32, w as u32, i as u32);
    let by_category: HashMap<String, serde_json::Value> = Category::ALL
        .iter()
        .map(|cat| {
            let cb = visible
                .iter()
                .filter(|f| f.category == *cat && f.severity == Severity::Breaking)
                .count();
            let cw = visible
                .iter()
                .filter(|f| f.category == *cat && f.severity == Severity::Warning)
                .count();
            let ci = visible
                .iter()
                .filter(|f| f.category == *cat && f.severity == Severity::Info)
                .count();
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
                "co_located_patterns": f.co_located_patterns,
                "col": f.col,
                "confidence": f.confidence.as_str(),
                "category": f.category.code(),
                "description": pat.map(|p| p.short_description).unwrap_or(""),
                "engine": f.engine.as_str(),
                "file": f.file,
                "guard_context": f.guard_context.as_str(),
                "header_cascade_count": f.header_cascade_count,
                "id": f.pattern_id,
                "impact": pat.map(|p| p.impact_statement).unwrap_or(""),
                "line": f.line,
                "matched_text": f.matched_text,
                "node_kind": f.node_kind,
                "replacement": pat.map(|p| p.replacement_strategy).unwrap_or(""),
                "review_required": f.review_required,
                "severity": f.severity.as_str(),
            })
        })
        .collect();
    let doc = serde_json::json!({
        "effort_band": band.as_str(),
        "effort_score": score,
        "findings": findings,
        "scan_metadata": {
            "duration_ms": report.duration_ms,
            "estimated_ms": report.stats.estimated_ms,
            "file_counts": file_counts,
            "line_count": report.stats.total_lines,
            "scan_root": report.root,
            "timestamp": iso8601_now(),
        },
        "summary": {
            "breaking": b,
            "total": visible.len(),
            "warning": w,
            "info": i,
            "by_category": by_category,
        },
        "verdict": verdict.as_str(),
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

fn escape_annotation_prop(s: &str) -> String {
    s.replace('%', "%25").replace(',', "%2C").replace(':', "%3A")
}

fn escape_annotation_data(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// GitHub Actions annotation lines (§6.8): BREAKING → `::error`,
/// WARNING → `::warning`, one per visible finding. The caller
/// emits these to stderr when the `CI` environment variable is
/// set.
pub fn github_annotations(
    report: &ScanReport,
    patterns: &[Pattern],
    min_severity: Severity,
    include_comments: bool,
) -> Vec<String> {
    visible(report, min_severity, include_comments)
        .iter()
        .filter(|f| f.severity != Severity::Info)
        .map(|f| {
            let level = if f.severity == Severity::Breaking {
                "error"
            } else {
                "warning"
            };
            let desc = pattern_text(patterns, &f.pattern_id)
                .map(|p| p.short_description)
                .unwrap_or("");
            format!(
                "::{level} file={},line={},col={}::[{}] {}",
                escape_annotation_prop(&f.file),
                f.line,
                f.col,
                f.pattern_id,
                escape_annotation_data(desc)
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::all_patterns;
    use crate::scan::{scan, ScanOptions};
    use crate::types::Confidence;
    use std::fs;

    fn drv_report() -> (ScanReport, Vec<Pattern>) {
        let tmp = tempfile::tempdir().unwrap();
        // Leak the tempdir path's lifetime into the scan only —
        // the report owns its texts, so the dir can drop after.
        let root = tmp.path().to_path_buf();
        fs::write(
            root.join("drv.c"),
            "#include <sys/slog.h>\nvoid f(void){ slogf(1, \"x\"); }\n",
        )
        .unwrap();
        let report = scan(&root, &ScanOptions::default()).unwrap();
        (report, all_patterns())
    }

    #[test]
    fn terminal_and_json_render_findings() {
        let (report, pats) = drv_report();
        let opts = RenderOptions::default();
        let term = render_terminal(&report, &pats, Severity::Info, &opts);
        assert!(term.contains("MIGRATE-LOG-001"), "{term}");
        assert!(term.contains("BREAKING: 2"), "{term}");
        assert!(term.contains("MIGRATION REQUIRED"), "{term}");
        assert!(term.contains("=== Migration Checklist ==="), "{term}");
        assert!(term.contains("→"), "{term}");
        assert!(term.contains("1 │ #include <sys/slog.h>"), "{term}");
        let json = render_json(&report, &pats, Severity::Info, &opts);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["summary"]["breaking"], 2);
        assert_eq!(parsed["findings"][0]["severity"], "BREAKING");
        assert_eq!(parsed["verdict"], "MIGRATION_REQUIRED");
        assert_eq!(parsed["effort_score"], 10);
        assert_eq!(parsed["effort_band"], "MINOR");
        let ts = parsed["scan_metadata"]["timestamp"].as_str().unwrap();
        assert_eq!(ts.len(), 20, "ISO8601 Z-format: {ts}");
        assert!(ts.ends_with('Z'));
        // Severity filter: min=Breaking drops INFO rows (none here).
        let breaking_only = render_json(&report, &pats, Severity::Breaking, &opts);
        let parsed_b: serde_json::Value = serde_json::from_str(&breaking_only).unwrap();
        assert_eq!(parsed_b["summary"]["total"], 2);
    }

    #[test]
    fn iso8601_formats_known_epochs() {
        assert_eq!(format_iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso8601(1_704_067_200), "2024-01-01T00:00:00Z");
        assert_eq!(format_iso8601(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn markdown_and_html_render_all_sections() {
        let (report, pats) = drv_report();
        let opts = RenderOptions::default();
        let md = render_markdown(&report, &pats, Severity::Info, &opts);
        assert!(md.contains("| Category | BREAKING |"), "{md}");
        assert!(md.contains("- [ ] Replace logging infrastructure"), "{md}");
        assert!(md.contains("```c"), "{md}");
        assert!(md.contains("<details><summary>"), "{md}");
        assert!(!md.contains('\x1b'), "markdown must carry no ANSI");

        let html = render_html(&report, &pats, Severity::Info, &opts);
        assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
        assert!(html.contains("<details>"), "{html}");
        assert!(html.contains("<mark>"), "{html}");
        assert!(html.contains("MIGRATION_REQUIRED") || html.contains("MIGRATION REQUIRED"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("http://"), "{html}");
        assert!(!html.contains("https://"), "{html}");
        assert!(!html.contains('\x1b'), "html must carry no ANSI");
    }

    #[test]
    fn annotations_use_github_protocol() {
        let (report, pats) = drv_report();
        let lines = github_annotations(&report, &pats, Severity::Info, false);
        assert_eq!(lines.len(), 2);
        assert!(
            lines.iter().any(|l| l.starts_with("::error file=drv.c,line=1,col=1::[MIGRATE-LOG-001]")),
            "{lines:?}"
        );
        // INFO findings never annotate; severity floor applies.
        let breaking_only = github_annotations(&report, &pats, Severity::Breaking, false);
        assert_eq!(breaking_only.len(), 2);
    }

    #[test]
    fn very_low_hidden_unless_include_comments() {
        let (mut report, pats) = drv_report();
        report.findings[0].confidence = Confidence::VeryLow;
        let hidden = render_json(&report, &pats, Severity::Info, &RenderOptions::default());
        let parsed: serde_json::Value = serde_json::from_str(&hidden).unwrap();
        assert_eq!(parsed["summary"]["total"], 1);
        let shown = render_json(
            &report,
            &pats,
            Severity::Info,
            &RenderOptions { include_comments: true, ..Default::default() },
        );
        let parsed: serde_json::Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(parsed["summary"]["total"], 2);
    }

    #[test]
    fn checklist_dedups_47_interrupt_findings_to_one_item() {
        // DoD: 47 InterruptAttach findings across 12 files → exactly
        // one interrupt checklist item.
        let mut report_findings = Vec::new();
        for n in 0..47u32 {
            report_findings.push(Finding {
                pattern_id: "MIGRATE-INT-001".into(),
                category: Category::Interrupt,
                severity: Severity::Breaking,
                confidence: Confidence::High,
                engine: crate::types::Engine::B,
                file: format!("src/f{}.c", n % 12),
                line: n + 1,
                col: 1,
                matched_text: "InterruptAttach".into(),
                node_kind: Some("call_expression".into()),
                guard_context: crate::types::GuardContext::None,
                co_located_patterns: Vec::new(),
                header_cascade_count: 0,
                review_required: false,
            });
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut report = scan(tmp.path(), &ScanOptions::default()).unwrap();
        report.findings = report_findings;
        let items = checklist_items(&report, Severity::Info, false);
        assert_eq!(items.len(), 1, "47 findings → one checklist item: {items:?}");
        assert_eq!(items[0].category, Some(Category::Interrupt));
        assert!(items[0].action.contains("InterruptAttachEvent"));
    }
}
