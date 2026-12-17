//! Stage 12 — porting report, PR description, patch set (§5.14).
//!
//! The report is built from [`PortState`] (the complete run history)
//! and rendered as Markdown, HTML, and JSON (§5.18). The generated
//! PR description is evidence-templated: it states only what this
//! run actually did, and says NOT VERIFIED wherever SDP/QEMU proof
//! is absent — it never claims a verification that did not happen.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use foundry_core::git::Git;
use serde::Serialize;

use crate::deploy::DeploymentReport;
use crate::diagnostics::{categorize, DiagCategory};
use crate::rules::{all_rules, RuleCategory};
use crate::smoke::{SmokeResult, SmokeVerdict};
use crate::state::{FirstBuildOutcome, LoopExit, PortState, Verdict};

/// Clean-verdict message (spec 16.4.2): shown when a run needed no
/// fixes and left nothing unresolved — a correct outcome for an
/// already-compatible project, communicated clearly instead of an
/// empty-looking report.
pub const CLEAN_MESSAGE: &str =
    "No violations found. This project may already support QNX or requires only minor verification.";

/// Computes the final verdict (§5.2.2) from loop + smoke outcomes.
pub fn compute_verdict(state: &PortState) -> Verdict {
    if matches!(
        state.first_build,
        Some(FirstBuildOutcome::ToolNotFound { .. } | FirstBuildOutcome::OutOfDisk)
    ) {
        return Verdict::Failed;
    }
    let smoke_ok = match &state.smoke {
        None => true,
        Some(result) => matches!(
            result.verdict,
            SmokeVerdict::Passed | SmokeVerdict::Skipped(_)
        ),
    };
    if state.loop_exit == Some(LoopExit::Success) && smoke_ok {
        Verdict::FullyPorted
    } else {
        Verdict::PartiallyPorted
    }
}

/// One rule's fixes, grouped for report §2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FixGroup {
    /// Rule category label.
    pub category: String,
    /// Rule id (0 = Stage 4 pre-build record).
    pub rule_id: u32,
    /// Catalog name (§5.9.2).
    pub rule_name: String,
    /// One-line description/rationale (§5.9.2).
    pub description: String,
    /// Whether the fix is safe to upstream.
    pub upstream_friendly: bool,
    /// Number of files touched and their change descriptions.
    pub files: Vec<(String, String)>,
}

/// One unresolved diagnostic (§5.14.1 §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnresolvedItem {
    /// Raw error message.
    pub message: String,
    /// `file:line`.
    pub location: String,
    /// Why no automatic fix is available.
    pub assessment: String,
    /// Suggested manual next step.
    pub guidance: String,
    /// Include chain that led here, when captured.
    pub include_chain: Vec<String>,
    /// Template root call site `file:line`, when this is a
    /// template-instantiation error (§5.17.4).
    pub instantiation_root: Option<String>,
}

/// Build history for one iteration (§5.14.1 §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryItem {
    /// Iteration number (0 = pre-build).
    pub iteration: u32,
    /// Errors at the start of the iteration.
    pub errors_before: usize,
    /// Errors after the rebuild (next iteration's start, or final).
    pub errors_after: usize,
    /// Rule ids applied.
    pub rules: Vec<u32>,
    /// Applied-fix descriptions.
    pub fixes: Vec<String>,
    /// Fixes reverted by the regression handler.
    pub reverted: Vec<String>,
}

/// The complete porting report (§5.14.1), machine-readable form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PortReport {
    /// Rule-database version used (§5.15.1).
    pub rule_db_version: String,
    /// Repository name.
    pub repo_name: String,
    /// Upstream URL exactly as given.
    pub url: String,
    /// Commit that was ported.
    pub clone_sha: Option<String>,
    /// Fix strategy label.
    pub strategy: String,
    /// Build system label, when detected.
    pub build_system: Option<String>,
    /// Every detected root build system, primary first (spec
    /// 16.4.1 multi-system projects report all candidates).
    pub detected_build_systems: Vec<String>,
    /// True when the run needed no fixes and left nothing
    /// unresolved (spec 16.4.2 clean verdict).
    pub clean: bool,
    /// Final verdict label.
    pub verdict: String,
    /// Human-readable build status.
    pub build_status: String,
    /// Smoke verdict label.
    pub smoke_verdict: String,
    /// Loop iterations recorded (excluding iteration 0).
    pub total_iterations: usize,
    /// Total applied fixes across iterations (excl. iteration 0).
    pub total_fixes: usize,
    /// Applied-fix counts by rule category.
    pub fixes_by_category: Vec<(String, usize)>,
    /// Files modified across all iterations.
    pub files_modified: Vec<String>,
    /// Unresolved error count at exit.
    pub unresolved_count: usize,
    /// Project already had partial QNX support (§5.17.3).
    pub existing_qnx_support: bool,
    /// Whether this is a header-only port (§5.17.1).
    pub header_only: bool,
    /// Fixes grouped by category then rule (§2).
    pub fixes: Vec<FixGroup>,
    /// Remaining errors (§3).
    pub unresolved: Vec<UnresolvedItem>,
    /// Per-iteration history (§4).
    pub history: Vec<HistoryItem>,
    /// Smoke test record (§5).
    pub smoke: Option<SmokeResult>,
    /// Deployment record, when deployed.
    pub deployment: Option<DeploymentReport>,
    /// Regression-handler notes.
    pub regressions: Vec<String>,
    /// Rule ids dropped by explicit-conflict resolution (§5.15.4).
    pub conflicts_dropped: Vec<u32>,
    /// Diagnostics suppressed by `__linux__` guards (§12.4 IT-PORT-010).
    pub suppressed_by_guard: Vec<crate::state::GuardSuppression>,
    /// Fixes safe to upstream (§6).
    pub upstream_friendly_fixes: usize,
    /// Fixes that should not go upstream (§6).
    pub not_upstream_friendly_fixes: usize,
}

fn category_label(category: RuleCategory) -> &'static str {
    match category {
        RuleCategory::Linker => "linker",
        RuleCategory::Header => "header",
        RuleCategory::Api => "api",
        RuleCategory::Sockopt => "sockopt",
        RuleCategory::Define => "define",
        RuleCategory::BuildSystem => "build-system",
    }
}

fn parse_rule_prefix(description: &str) -> Option<u32> {
    let rest = description.strip_prefix("rule ")?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn error_count(diags: &[crate::diagnostics::PortDiagnostic]) -> usize {
    diags.iter().filter(|d| d.severity.is_error()).count()
}

fn guidance_for(diag: &crate::diagnostics::PortDiagnostic) -> (String, String) {
    match categorize(diag) {
        DiagCategory::MissingHeader(header) => (
            format!(
                "Header '{header}' is missing on QNX and no rule matched this diagnostic automatically."
            ),
            "Provide the header (or a libqnxcompat-style stub), guard the include for QNX, or locate the QNX sysroot equivalent.".into(),
        ),
        DiagCategory::UndefinedSymbol(symbol) => (
            format!("Symbol '{symbol}' is unresolved and no rule matched it automatically."),
            "Check whether QNX provides the symbol under a different name/library, or replace the call with the platform equivalent.".into(),
        ),
        DiagCategory::UndefinedMacro(name) => (
            format!("Macro '{name}' is not defined by QNX headers."),
            "Guard the use with #ifdef, or define the macro compatibly before the include that needs it.".into(),
        ),
        DiagCategory::LinkerError => (
            "Linker error not matched by the linker rules (1-4, 36).".into(),
            "Inspect the undefined symbols and the link line; the library may need -lsocket or the symbol may not exist on QNX.".into(),
        ),
        DiagCategory::Other => (
            "No rule matched this diagnostic.".into(),
            "Fix manually, or see the 37-rule catalog (§5.9.2) for the closest known pattern.".into(),
        ),
    }
}

/// Builds the report from the accumulated pipeline state.
pub fn build_report(state: &PortState) -> PortReport {
    let verdict = state.verdict.unwrap_or_else(|| compute_verdict(state));
    let rules_by_id: HashMap<u32, _> = all_rules()
        .into_iter()
        .map(|r| (u32::from(r.id), r))
        .collect();

    // Group applied fixes by rule (iteration 0 = pre-build pseudo-rule).
    let mut groups: BTreeMap<u32, FixGroup> = BTreeMap::new();
    let mut files_modified: Vec<String> = Vec::new();
    let mut total_fixes = 0usize;
    for record in &state.iterations {
        for file in &record.files_modified {
            if !files_modified.contains(file) {
                files_modified.push(file.clone());
            }
        }
        for description in &record.applied_fixes {
            if record.number > 0 {
                total_fixes += 1;
            }
            let rule_id = parse_rule_prefix(description).unwrap_or(0);
            let group = groups.entry(rule_id).or_insert_with(|| {
                if rule_id == 0 {
                    FixGroup {
                        category: "toolchain".into(),
                        rule_id: 0,
                        rule_name: "Pre-build (Stage 4)".into(),
                        description: "Fixes carried by the generated toolchain configuration (§5.6.6).".into(),
                        upstream_friendly: true,
                        files: Vec::new(),
                    }
                } else if let Some(rule) = rules_by_id.get(&rule_id) {
                    FixGroup {
                        category: category_label(rule.category).into(),
                        rule_id,
                        rule_name: rule.name.to_string(),
                        description: rule.description.to_string(),
                        upstream_friendly: rule.upstream_friendly,
                        files: Vec::new(),
                    }
                } else {
                    FixGroup {
                        category: "unknown".into(),
                        rule_id,
                        rule_name: format!("Rule {rule_id}"),
                        description: String::new(),
                        upstream_friendly: false,
                        files: Vec::new(),
                    }
                }
            });
            // Attach this iteration's modified files (first-seen wins
            // per file+rule pair to keep the listing compact).
            for file in &record.files_modified {
                if !group.files.iter().any(|(f, _)| f == file) {
                    group.files.push((file.clone(), description.clone()));
                }
            }
        }
    }
    let fixes: Vec<FixGroup> = groups.into_values().collect();
    // Count individual fixes, not groups, for the §6 split.
    let (mut upstream_fixes, mut not_upstream_fixes) = (0usize, 0usize);
    {
        let friendly: std::collections::HashSet<u32> = fixes
            .iter()
            .filter(|g| g.upstream_friendly)
            .map(|g| g.rule_id)
            .collect();
        for record in state.iterations.iter().filter(|r| r.number > 0) {
            for description in &record.applied_fixes {
                let rule_id = parse_rule_prefix(description).unwrap_or(0);
                if friendly.contains(&rule_id) {
                    upstream_fixes += 1;
                } else {
                    not_upstream_fixes += 1;
                }
            }
        }
    }

    let mut fixes_by_category: BTreeMap<String, usize> = BTreeMap::new();
    for record in state.iterations.iter().filter(|r| r.number > 0) {
        for description in &record.applied_fixes {
            let rule_id = parse_rule_prefix(description).unwrap_or(0);
            let label = rules_by_id
                .get(&rule_id)
                .map(|r| category_label(r.category).to_string())
                .unwrap_or_else(|| "unknown".into());
            *fixes_by_category.entry(label).or_insert(0) += 1;
        }
    }

    let iterations: Vec<&crate::state::IterationRecord> =
        state.iterations.iter().filter(|r| r.number > 0).collect();
    let history: Vec<HistoryItem> = state
        .iterations
        .iter()
        .enumerate()
        .map(|(idx, record)| HistoryItem {
            iteration: record.number,
            errors_before: error_count(&record.diagnostics),
            errors_after: match state.iterations.get(idx + 1) {
                Some(next) => error_count(&next.diagnostics),
                None => state.unresolved.len(),
            },
            rules: record.matched_rules.clone(),
            fixes: record.applied_fixes.clone(),
            reverted: record.reverted_fixes.clone(),
        })
        .collect();

    let build_status = match &state.first_build {
        Some(FirstBuildOutcome::Success) => "SUCCESS (clean first build, §5.7.4)".to_string(),
        Some(outcome) => match &state.loop_exit {
            Some(LoopExit::Success) => format!(
                "SUCCESS after {} iteration(s) (first build: {})",
                iterations.len(),
                outcome.as_str()
            ),
            Some(exit) => format!(
                "FAILED — loop exit {} (first build: {})",
                exit.as_str(),
                outcome.as_str()
            ),
            None => format!("FAILED (first build: {})", outcome.as_str()),
        },
        None => "NOT RUN".to_string(),
    };

    PortReport {
        rule_db_version: if state.rule_db_version.is_empty() {
            crate::rules::RULE_DB_VERSION.to_string()
        } else {
            state.rule_db_version.clone()
        },
        repo_name: state.repo_name.clone(),
        url: state.options.url.clone(),
        clone_sha: state.clone_sha.clone(),
        strategy: state.options.strategy.to_string(),
        build_system: state
            .detection
            .as_ref()
            .map(|d| d.system().as_str().to_string()),
        detected_build_systems: state
            .detection
            .as_ref()
            .map(|d| d.all_systems())
            .unwrap_or_default(),
        clean: total_fixes == 0
            && state.unresolved.is_empty()
            && verdict == Verdict::FullyPorted,
        verdict: verdict.as_str().to_string(),
        build_status,
        smoke_verdict: state
            .smoke
            .as_ref()
            .map(|s| s.verdict.label())
            .unwrap_or_else(|| "SKIPPED".into()),
        total_iterations: iterations.len(),
        total_fixes,
        fixes_by_category: fixes_by_category.into_iter().collect(),
        files_modified,
        unresolved_count: state.unresolved.len(),
        existing_qnx_support: state.existing_qnx_support,
        header_only: state
            .detection
            .as_ref()
            .map(|d| d.header_only)
            .unwrap_or(false),
        fixes,
        unresolved: state
            .unresolved
            .iter()
            .map(|diag| {
                let (assessment, guidance) = guidance_for(diag);
                UnresolvedItem {
                    message: diag.message.clone(),
                    location: format!("{}:{}", diag.file, diag.line),
                    assessment,
                    guidance,
                    include_chain: diag.include_chain.clone(),
                    instantiation_root: diag
                        .template_root()
                        .map(|(file, line)| format!("{file}:{line}")),
                }
            })
            .collect(),
        history,
        smoke: state.smoke.clone(),
        deployment: state.deployment.clone(),
        regressions: state.regressions.clone(),
        conflicts_dropped: state.conflicts_dropped.clone(),
        suppressed_by_guard: state.suppressed_by_guard.clone(),
        upstream_friendly_fixes: upstream_fixes,
        not_upstream_friendly_fixes: not_upstream_fixes,
    }
}

fn md_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('|', "\\|")
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Renders the Markdown report (§5.14.1 sections 1–6).
pub fn render_markdown(report: &PortReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Porting Report — {}\n\n", report.repo_name));
    out.push_str("## 1. Executive Summary\n\n");
    out.push_str(&format!("- **Project:** {} ({})\n", report.repo_name, report.url));
    out.push_str(&format!(
        "- **Commit ported:** {}\n",
        report.clone_sha.as_deref().unwrap_or("(unknown)")
    ));
    out.push_str(&format!("- **Verdict:** {}\n", report.verdict));
    if report.clean {
        out.push_str(&format!("- **Assessment:** {CLEAN_MESSAGE}\n"));
    }
    if report.detected_build_systems.len() > 1 {
        out.push_str(&format!(
            "- **Build systems detected:** {}\n",
            report.detected_build_systems.join(", ")
        ));
    }
    out.push_str(&format!("- **Build status:** {}\n", report.build_status));
    out.push_str(&format!("- **Smoke test:** {}\n", report.smoke_verdict));
    out.push_str(&format!("- **Iterations:** {}\n", report.total_iterations));
    out.push_str(&format!("- **Fixes applied:** {}\n", report.total_fixes));
    if !report.fixes_by_category.is_empty() {
        let parts: Vec<String> = report
            .fixes_by_category
            .iter()
            .map(|(c, n)| format!("{c}: {n}"))
            .collect();
        out.push_str(&format!("- **Fixes by category:** {}\n", parts.join(", ")));
    }
    out.push_str(&format!("- **Files modified:** {}\n", report.files_modified.len()));
    out.push_str(&format!(
        "- **Unresolved errors:** {}\n",
        report.unresolved_count
    ));
    out.push_str(&format!(
        "- **Rule database version:** {}\n",
        report.rule_db_version
    ));
    if report.header_only {
        out.push_str("- **Header-only library:** yes (compile-check program used, §5.17.1)\n");
    }
    if report.existing_qnx_support {
        out.push_str("- **Existing QNX support:** yes — this project already carried partial QNX support (§5.17.3)\n");
    }
    if let Some(deployment) = &report.deployment {
        out.push_str(&format!(
            "- **Deployed to:** instance `{}` at `{}` ({} artifact(s))\n",
            deployment.instance,
            deployment.remote_dir,
            deployment.artifacts.len()
        ));
    }

    out.push_str("\n## 2. What Was Fixed\n\n");
    if report.fixes.is_empty() {
        out.push_str("No fixes were applied.\n");
    }
    for group in &report.fixes {
        out.push_str(&format!(
            "### Rule {} — {} ({})\n\n",
            group.rule_id, group.rule_name, group.category
        ));
        out.push_str(&format!("{}\n\n", group.description));
        out.push_str(&format!(
            "- Upstream-friendly: {}\n",
            if group.upstream_friendly { "yes" } else { "no" }
        ));
        for (file, description) in &group.files {
            out.push_str(&format!("- `{file}`: {}\n", md_escape(description)));
        }
        out.push('\n');
    }
    if !report.conflicts_dropped.is_empty() {
        out.push_str(&format!(
            "Rules dropped by explicit-conflict resolution (§5.15.4): {:?}\n",
            report.conflicts_dropped
        ));
    }
    if !report.suppressed_by_guard.is_empty() {
        out.push_str(&format!(
            "Diagnostics suppressed by `__linux__` guards (§12.4 IT-PORT-010): {}\n",
            report.suppressed_by_guard.len()
        ));
        for entry in &report.suppressed_by_guard {
            out.push_str(&format!("- `{}`:{}\n", entry.file, entry.line));
        }
    }

    out.push_str("\n## 3. What Remains\n\n");
    if report.unresolved.is_empty() {
        out.push_str("Nothing unresolved — the build is clean.\n");
    }
    for item in &report.unresolved {
        out.push_str(&format!("- **{}** — {}\n", item.location, md_escape(&item.message)));
        out.push_str(&format!("  - Assessment: {}\n", item.assessment));
        out.push_str(&format!("  - Suggested fix: {}\n", item.guidance));
        if !item.include_chain.is_empty() {
            out.push_str(&format!(
                "  - Include chain: {}\n",
                item.include_chain.join(" ← ")
            ));
        }
        if let Some(root) = &item.instantiation_root {
            out.push_str(&format!(
                "  - Template root call site: `{root}` (fix there, not in the template definition)\n"
            ));
        }
    }

    out.push_str("\n## 4. Build History\n\n");
    for entry in &report.history {
        out.push_str(&format!(
            "- Iteration {}: {} → {} error(s); rules {:?}; {} fix(es) applied\n",
            entry.iteration,
            entry.errors_before,
            entry.errors_after,
            entry.rules,
            entry.fixes.len()
        ));
        for fix in &entry.fixes {
            out.push_str(&format!("  - {}\n", md_escape(fix)));
        }
        for reverted in &entry.reverted {
            out.push_str(&format!("  - reverted: {}\n", reverted));
        }
    }
    if !report.regressions.is_empty() {
        out.push_str("\nRegressions handled:\n");
        for note in &report.regressions {
            out.push_str(&format!("- {}\n", md_escape(note)));
        }
    }

    out.push_str("\n## 5. Smoke Test Results\n\n");
    match &report.smoke {
        Some(smoke) => {
            out.push_str(&format!("- **Verdict:** {}\n", smoke.verdict.label()));
            if let Some(strategy) = smoke.strategy {
                out.push_str(&format!("- **Strategy:** {}\n", strategy.label()));
            }
            out.push_str(&format!("- **Binary:** `{}`\n", smoke.binary));
            if !smoke.detail.is_empty() {
                out.push_str(&format!("- **Detail:** {}\n", md_escape(&smoke.detail)));
            }
            if !smoke.output_tail.trim().is_empty() {
                out.push_str(&format!(
                    "\n```\n{}\n```\n",
                    smoke.output_tail.trim_end()
                ));
            }
        }
        None => out.push_str("Smoke test was not run.\n"),
    }

    out.push_str("\n## 6. Upstream PR Guidance\n\n");
    out.push_str(&format!(
        "- Upstream-friendly fixes: {}\n- Fixes to keep QNX-local: {}\n",
        report.upstream_friendly_fixes, report.not_upstream_friendly_fixes
    ));
    out.push_str("- Patch set: `report/patches/` (per-iteration) and `report/qnx-port.patch` (combined).\n");
    out.push_str("- PR description draft: `report/pr-description.md`.\n");
    out
}

/// Renders the single-file HTML report (§5.18).
pub fn render_html(report: &PortReport) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
    out.push_str(&format!("<title>Porting Report — {}</title></head><body>\n", html_escape(&report.repo_name)));
    out.push_str(&format!("<h1>Porting Report — {}</h1>\n", html_escape(&report.repo_name)));
    out.push_str("<h2>1. Executive Summary</h2><ul>\n");
    out.push_str(&format!("<li>Project: {} ({})</li>\n", html_escape(&report.repo_name), html_escape(&report.url)));
    out.push_str(&format!("<li>Verdict: <strong>{}</strong></li>\n", html_escape(&report.verdict)));
    if report.clean {
        out.push_str(&format!("<li>Assessment: {}</li>\n", html_escape(CLEAN_MESSAGE)));
    }
    out.push_str(&format!("<li>Build: {}</li>\n", html_escape(&report.build_status)));
    out.push_str(&format!("<li>Smoke test: {}</li>\n", html_escape(&report.smoke_verdict)));
    out.push_str(&format!("<li>Iterations: {} · Fixes: {} · Files modified: {} · Unresolved: {}</li>\n",
        report.total_iterations, report.total_fixes, report.files_modified.len(), report.unresolved_count));
    out.push_str(&format!("<li>Rule database: {}</li>\n", html_escape(&report.rule_db_version)));
    out.push_str("</ul>\n<h2>2. What Was Fixed</h2>\n");
    for group in &report.fixes {
        out.push_str(&format!(
            "<h3>Rule {} — {} ({})</h3><p>{}</p><ul>",
            group.rule_id,
            html_escape(&group.rule_name),
            html_escape(&group.category),
            html_escape(&group.description)
        ));
        for (file, description) in &group.files {
            out.push_str(&format!("<li><code>{}</code>: {}</li>", html_escape(file), html_escape(description)));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("<h2>3. What Remains</h2>\n");
    if report.unresolved.is_empty() {
        out.push_str("<p>Nothing unresolved — the build is clean.</p>\n");
    } else {
        out.push_str("<ul>");
        for item in &report.unresolved {
            out.push_str(&format!(
                "<li><strong>{}</strong> — {}<br>{} Suggested: {}</li>",
                html_escape(&item.location),
                html_escape(&item.message),
                html_escape(&item.assessment),
                html_escape(&item.guidance)
            ));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("<h2>4. Build History</h2><ul>\n");
    for entry in &report.history {
        out.push_str(&format!(
            "<li>Iteration {}: {} → {} error(s), rules {:?}, {} fix(es)</li>",
            entry.iteration, entry.errors_before, entry.errors_after, entry.rules, entry.fixes.len()
        ));
    }
    out.push_str("</ul>\n<h2>5. Smoke Test Results</h2>\n");
    match &report.smoke {
        Some(smoke) => {
            out.push_str(&format!("<p><strong>{}</strong> — {}</p>", html_escape(&smoke.verdict.label()), html_escape(&smoke.detail)));
            if !smoke.output_tail.trim().is_empty() {
                out.push_str(&format!("<pre>{}</pre>", html_escape(smoke.output_tail.trim_end())));
            }
        }
        None => out.push_str("<p>Smoke test was not run.</p>\n"),
    }
    out.push_str("<h2>6. Upstream PR Guidance</h2>\n");
    out.push_str(&format!(
        "<p>Upstream-friendly fixes: {} · Keep QNX-local: {} · Patch set: <code>report/qnx-port.patch</code></p>\n",
        report.upstream_friendly_fixes, report.not_upstream_friendly_fixes
    ));
    out.push_str("</body></html>\n");
    out
}

/// Generates the upstream PR description (§5.14.2), templated from
/// what this run actually did.
pub fn generate_pr_description(state: &PortState, report: &PortReport) -> String {
    let mut out = String::new();
    out.push_str("# Add QNX 8.0 support\n\n");
    out.push_str("## Background\n\n");
    out.push_str(
        "QNX is a commercial real-time operating system used extensively in automotive, \
         medical, and industrial systems. Adding QNX 8.0 support lets this project build \
         and run on those platforms with the QNX SDP 8.0 `qcc` cross-compiler. The changes \
         below are guarded so that Linux behaviour is unchanged.\n\n",
    );
    out.push_str("## Changes\n\n");
    if report.fixes.is_empty() {
        out.push_str("No source changes were required.\n\n");
    }
    for group in &report.fixes {
        if group.rule_id == 0 {
            continue; // toolchain-carried fixes ship in the toolchain file, not the patch
        }
        out.push_str(&format!(
            "- {} — {} ({})\n",
            group.description, group.rule_name, group.category
        ));
    }
    out.push('\n');
    out.push_str("## Testing\n\n");
    match state.loop_exit {
        Some(LoopExit::Success) => {
            out.push_str(&format!(
                "Compiled with zero errors after {} auto-fix iteration(s) ({} fix(es) applied) \
                 using QNX Foundry against `qcc`.\n\n",
                report.total_iterations, report.total_fixes
            ));
        }
        Some(exit) => {
            out.push_str(&format!(
                "The porting run did not fully converge (loop exit: {}); {} error(s) remain. \
                 This patch set is therefore partial — see the porting report for details.\n\n",
                exit.as_str(),
                report.unresolved_count
            ));
        }
        None => {
            out.push_str("The first build succeeded without source changes (clean port).\n\n");
        }
    }
    match &report.smoke {
        Some(smoke) if smoke.verdict == SmokeVerdict::Passed => {
            out.push_str(&format!(
                "Smoke-tested on QNX 8.0 in QEMU ({} strategy): the binary loaded and ran cleanly.\n\n",
                smoke
                    .strategy
                    .map(|s| s.label())
                    .unwrap_or("unknown")
            ));
        }
        Some(smoke) => {
            out.push_str(&format!(
                "Smoke test result: {} — NOT VERIFIED on QEMU for this patch set.\n\n",
                smoke.verdict.label()
            ));
        }
        None => {
            out.push_str("Smoke test was not run. NOT VERIFIED on QEMU for this patch set.\n\n");
        }
    }
    out.push_str(
        "NOTE: generated by QNX Foundry from an automated porting run. Please verify \
         the build on QNX SDP 8.0 before merging.\n\n",
    );
    out.push_str("## Build instructions for QNX\n\n");
    if let Some(toolchain) = &state.toolchain_config {
        out.push_str(&format!(
            "```sh\ncmake -S . -B build/qnx -DCMAKE_TOOLCHAIN_FILE={}\ncmake --build build/qnx\n```\n",
            toolchain.display()
        ));
    } else {
        out.push_str("```sh\ncmake -S . -B build/qnx -DCMAKE_TOOLCHAIN_FILE=<generated-qnx-toolchain.cmake>\ncmake --build build/qnx\n```\n");
    }
    out
}

/// Writes the full Stage 12 artifact set under `<workspace>/report/`
/// and returns the report directory.
pub fn write_report_set(state: &PortState, workspace: &Path) -> Result<PathBuf, String> {
    let report = build_report(state);
    let dir = workspace.join("report");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    std::fs::write(dir.join("port-report.md"), render_markdown(&report))
        .map_err(|e| format!("could not write port-report.md: {e}"))?;
    std::fs::write(dir.join("port-report.html"), render_html(&report))
        .map_err(|e| format!("could not write port-report.html: {e}"))?;
    let json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("could not serialize report: {e}"))?;
    std::fs::write(dir.join("port-report.json"), json)
        .map_err(|e| format!("could not write port-report.json: {e}"))?;
    std::fs::write(
        dir.join("pr-description.md"),
        generate_pr_description(state, &report),
    )
    .map_err(|e| format!("could not write pr-description.md: {e}"))?;

    // Patch set (§5.14.3): per-iteration format-patch files plus one
    // combined diff. Best-effort: a clean port has no commits.
    let patches_dir = dir.join("patches");
    let _ = std::fs::create_dir_all(&patches_dir);
    let mut patch_note = String::new();
    if let (Some(repo), Some(sha)) = (&state.repo_path, &state.clone_sha) {
        let range = format!("{sha}..HEAD");
        match Git::discover() {
            Ok(git) => {
                match git.format_patch(repo, &range, &patches_dir) {
                    Ok(_) => {}
                    Err(err) => patch_note = format!("per-iteration patches unavailable: {err:#}"),
                }
                match git.diff_range(repo, &range) {
                    Ok(diff) if !diff.trim().is_empty() => {
                        let _ = std::fs::write(dir.join("qnx-port.patch"), diff);
                    }
                    Ok(_) => patch_note.push_str(" combined patch empty (no diff)."),
                    Err(err) => patch_note.push_str(&format!(" combined patch unavailable: {err:#}")),
                }
            }
            Err(err) => patch_note = format!("patch generation unavailable: {err:#}"),
        }
    }
    if patch_note.is_empty() {
        patch_note = "Per-iteration patches in `patches/`; combined patch in `qnx-port.patch`.".into();
    }
    let _ = std::fs::write(
        patches_dir.join("README.txt"),
        format!("Patch set generated from the qnx-port branch.\n{patch_note}\n"),
    );
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::PortDiagnostic;
    use crate::state::{IterationRecord, LoopExit, PortOptions};

    fn diag(file: &str, line: u32, message: &str) -> PortDiagnostic {
        PortDiagnostic::new(
            file.into(),
            line,
            1,
            crate::diagnostics::DiagSeverity::Error,
            message.into(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    fn base_state() -> PortState {
        let mut state = PortState::new(PortOptions::new("https://github.com/gabime/spdlog"));
        state.repo_name = "spdlog".into();
        state.clone_sha = Some("abc123".into());
        state.first_build = Some(FirstBuildOutcome::CompileErrors { count: 2 });
        state
    }

    #[test]
    fn verdict_mapping() {
        let mut s = base_state();
        s.loop_exit = Some(LoopExit::Success);
        assert_eq!(compute_verdict(&s), Verdict::FullyPorted);

        s.smoke = Some(SmokeResult::skipped("bin", "not requested"));
        assert_eq!(compute_verdict(&s), Verdict::FullyPorted);

        s.smoke = Some(SmokeResult {
            binary: "bin".into(),
            strategy: None,
            verdict: SmokeVerdict::FailedLibrary("libx.so".into()),
            detail: String::new(),
            output_tail: String::new(),
        });
        assert_eq!(compute_verdict(&s), Verdict::PartiallyPorted);

        s.loop_exit = Some(LoopExit::Stall);
        s.smoke = None;
        assert_eq!(compute_verdict(&s), Verdict::PartiallyPorted);

        s.first_build = Some(FirstBuildOutcome::ToolNotFound { tool: "cmake".into() });
        assert_eq!(compute_verdict(&s), Verdict::Failed);
    }

    fn converged_state() -> PortState {
        let mut s = base_state();
        s.loop_exit = Some(LoopExit::Success);
        let d = diag("src/main.c", 1, "sys/epoll.h: No such file or directory");
        s.iterations.push(IterationRecord {
            number: 1,
            diagnostics: vec![d],
            matched_rules: vec![5],
            applied_fixes: vec!["rule 5: replaced <sys/epoll.h> with <qnxcompat/epoll.h>".into()],
            reverted_fixes: Vec::new(),
            files_modified: vec!["src/main.c".into()],
        });
        s
    }

    #[test]
    fn build_report_groups_fixes_and_counts() {
        let report = build_report(&converged_state());
        assert_eq!(report.verdict, "FULLY PORTED");
        assert_eq!(report.total_fixes, 1);
        assert_eq!(report.fixes.len(), 1);
        assert_eq!(report.fixes[0].rule_id, 5);
        assert_eq!(report.fixes[0].rule_name, "epoll.h");
        assert_eq!(report.fixes[0].files, vec![("src/main.c".into(), "rule 5: replaced <sys/epoll.h> with <qnxcompat/epoll.h>".into())]);
        assert_eq!(report.files_modified, vec!["src/main.c".to_string()]);
        assert!(report.build_status.contains("SUCCESS"), "{}", report.build_status);
        assert_eq!(report.rule_db_version, crate::rules::RULE_DB_VERSION);
    }

    #[test]
    fn clean_port_reports_clean_assessment() {
        // Spec 16.4.2: zero fixes + nothing unresolved + FULLY
        // PORTED verdict is a clean report, communicated with the
        // standard "no violations" assessment (not an empty error).
        let mut s = base_state();
        s.loop_exit = Some(LoopExit::Success);
        s.first_build = Some(FirstBuildOutcome::Success);
        let report = build_report(&s);
        assert!(report.clean, "{report:?}");
        assert_eq!(report.total_fixes, 0);
        assert!(report.unresolved.is_empty());
        assert!(render_markdown(&report).contains(CLEAN_MESSAGE));
        assert!(render_html(&report).contains(CLEAN_MESSAGE));
        let v = serde_json::to_value(&report).unwrap();
        assert_eq!(v["clean"], serde_json::json!(true));
        // A port that applied fixes is never "clean".
        assert!(!build_report(&converged_state()).clean);
    }

    #[test]
    fn report_lists_all_detected_build_systems() {
        // Spec 16.4.1: multi-system projects report every detected
        // system in the JSON report, not just the winner.
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("CMakeLists.txt"),
            "project(demo)\nadd_executable(demo main.c)\n",
        )
        .unwrap();
        std::fs::create_dir(tmp.path().join("cmake")).unwrap();
        std::fs::write(tmp.path().join("main.c"), "int main(void){return 0;}\n").unwrap();
        std::fs::write(
            tmp.path().join("meson.build"),
            "project('demo', 'c')\nexecutable('demo', 'main.c')\n",
        )
        .unwrap();
        let mut s = base_state();
        s.loop_exit = Some(LoopExit::Success);
        s.first_build = Some(FirstBuildOutcome::Success);
        s.detection = Some(crate::detect::detect_build_systems(tmp.path()));
        let report = build_report(&s);
        assert_eq!(
            report.detected_build_systems.len(),
            2,
            "{:?}",
            report.detected_build_systems
        );
        assert!(report.detected_build_systems.contains(&"cmake".to_string()));
        assert!(report.detected_build_systems.contains(&"meson".to_string()));
        let v = serde_json::to_value(&report).unwrap();
        assert_eq!(v["detected_build_systems"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn markdown_and_html_contain_sections_and_escape() {
        let mut s = converged_state();
        s.unresolved = vec![diag("src/x.c", 9, "'foo' was not declared in this scope")];
        s.smoke = Some(SmokeResult {
            binary: "/tmp/demo".into(),
            strategy: Some(crate::smoke::SmokeStrategy::TimeoutRun),
            verdict: SmokeVerdict::Inconclusive,
            detail: "silent <b>run</b>".into(),
            output_tail: "<script>alert(1)</script>".into(),
        });
        let report = build_report(&s);
        let md = render_markdown(&report);
        for section in [
            "# Porting Report",
            "## 1. Executive Summary",
            "## 2. What Was Fixed",
            "## 3. What Remains",
            "## 4. Build History",
            "## 5. Smoke Test Results",
            "## 6. Upstream PR Guidance",
        ] {
            assert!(md.contains(section), "missing {section}:\n{md}");
        }
        let html = render_html(&report);
        assert!(!html.contains("<script>alert(1)</script>"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
    }

    #[test]
    fn pr_description_is_evidence_templated() {
        let s = converged_state(); // no smoke recorded
        let report = build_report(&s);
        let pr = generate_pr_description(&s, &report);
        assert!(pr.contains("NOT VERIFIED"), "{pr}");
        assert!(!pr.contains("Verified with a smoke test"), "{pr}");
        assert!(pr.contains("epoll"), "{pr}");

        let mut s2 = converged_state();
        s2.smoke = Some(SmokeResult {
            binary: "/tmp/demo".into(),
            strategy: Some(crate::smoke::SmokeStrategy::HelpFlag),
            verdict: SmokeVerdict::Passed,
            detail: String::new(),
            output_tail: "usage".into(),
        });
        let report2 = build_report(&s2);
        let pr2 = generate_pr_description(&s2, &report2);
        assert!(pr2.contains("Smoke-tested on QNX 8.0 in QEMU"), "{pr2}");
    }

    #[test]
    fn write_report_set_on_fixture_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let git = Git::with_bin("git");
        git.init(&repo).unwrap();
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "Test")] {
            std::process::Command::new("git")
                .arg("-C").arg(&repo).args(["config", k, v]).status().unwrap();
        }
        std::fs::write(repo.join("a.c"), "int a;\n").unwrap();
        git.stage(&repo, &[repo.join("a.c")]).unwrap();
        git.commit(&repo, "base", None).unwrap();
        let sha = git.head_sha(&repo).unwrap();
        std::fs::write(repo.join("a.c"), "int a; int b;\n").unwrap();
        git.stage(&repo, &[repo.join("a.c")]).unwrap();
        git.commit(&repo, "fix(qnx): port iteration 1", Some(("Test", "t@example.com"))).unwrap();

        let mut s = converged_state();
        s.repo_path = Some(repo.clone());
        s.clone_sha = Some(sha);
        let ws = tmp.path().join("ws");
        let dir = write_report_set(&s, &ws).unwrap();
        assert!(dir.join("port-report.md").is_file());
        assert!(dir.join("port-report.html").is_file());
        assert!(dir.join("port-report.json").is_file());
        assert!(dir.join("pr-description.md").is_file());
        let combined = std::fs::read_to_string(dir.join("qnx-port.patch")).unwrap();
        assert!(combined.contains("int b;"), "{combined}");
        let patches: Vec<_> = std::fs::read_dir(dir.join("patches"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "patch"))
            .collect();
        assert_eq!(patches.len(), 1, "{patches:?}");
    }
}
