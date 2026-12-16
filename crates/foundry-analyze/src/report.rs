//! §7.1.5 report model: summary verdict, capability rows,
//! startup-order annotations. Renderers live in `output.rs`.

use std::collections::HashMap;

use crate::abt::{BuildfileRoot, LintSeverity, ParseError, ParseOutcome};
use crate::capabilities::CapabilitiesDb;
use crate::rules::{executable_nodes, Finding, ServicesProfile};

/// §7.3 shared report-envelope identifiers for both analyze
/// tools (JSON `tool_id`).
pub const TOOL_ID_BUILDFILE: &str = "analyze-buildfile";
pub const TOOL_ID_LOGS: &str = "analyze-logs";

/// Shared §7.3 verdict styling: ANSI color code for a verdict
/// label from either tool's vocabulary (7A: INVALID/UNSAFE/
/// WARNINGS/CLEAN; 7B: CRITICAL/DEGRADED/HEALTHY).
pub fn verdict_ansi_code(label: &str) -> &'static str {
    match label {
        "INVALID" | "UNSAFE" | "CRITICAL" => "31",
        "WARNINGS" | "DEGRADED" => "33",
        _ => "32",
    }
}

/// Overall verdict (§7.1.5): INVALID (parse errors) >
/// UNSAFE (any ERROR finding) > WARNINGS (any WARNING) > CLEAN.
/// INFO-only reports are CLEAN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Invalid,
    Unsafe,
    Warnings,
    Clean,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Invalid => "INVALID",
            Verdict::Unsafe => "UNSAFE",
            Verdict::Warnings => "WARNINGS",
            Verdict::Clean => "CLEAN",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Verdict::Invalid => "⛔",
            Verdict::Unsafe => "🔴",
            Verdict::Warnings => "🟡",
            Verdict::Clean => "🟢",
        }
    }
}

/// One capability-summary row (§7.1.5 §4): a started executable
/// against the capabilities database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityRow {
    pub executable: String,
    pub required: Vec<String>,
    pub declared: Vec<String>,
    pub missing: Vec<String>,
    pub status: CapStatus,
    pub file: String,
    pub physical_line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapStatus {
    /// All required abilities declared.
    Ok,
    /// Known to the DB but missing required abilities.
    Missing,
    /// Not in the capabilities database (⚪).
    Unknown,
}

impl CapStatus {
    pub fn glyph(self) -> &'static str {
        match self {
            CapStatus::Ok => "✅",
            CapStatus::Missing => "🔴",
            CapStatus::Unknown => "⚪",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            CapStatus::Ok => "ok",
            CapStatus::Missing => "missing",
            CapStatus::Unknown => "unknown",
        }
    }
}

/// The complete §7.1.5 report data (findings already filtered
/// by the caller: `--rule` and `--severity`).
pub struct LintReport {
    pub buildfile: String,
    pub include_chain: Vec<String>,
    pub logical_lines: usize,
    pub parse_errors: Vec<ParseError>,
    pub findings: Vec<Finding>,
    pub root: BuildfileRoot,
    pub sources: HashMap<String, String>,
    pub services_profile: ServicesProfile,
}

impl LintReport {
    pub fn new(outcome: ParseOutcome, findings: Vec<Finding>, profile: ServicesProfile) -> Self {
        let include_chain: Vec<String> = outcome
            .include_chain
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let buildfile = include_chain.first().cloned().unwrap_or_default();
        LintReport {
            buildfile,
            include_chain,
            logical_lines: outcome.logical_lines,
            parse_errors: outcome.errors,
            findings,
            root: outcome.root,
            sources: outcome.sources,
            services_profile: profile,
        }
    }

    pub fn verdict(&self) -> Verdict {
        if !self.parse_errors.is_empty() {
            return Verdict::Invalid;
        }
        if self
            .findings
            .iter()
            .any(|f| f.severity == LintSeverity::Error)
        {
            return Verdict::Unsafe;
        }
        if self
            .findings
            .iter()
            .any(|f| f.severity == LintSeverity::Warning)
        {
            return Verdict::Warnings;
        }
        Verdict::Clean
    }

    /// (errors, warnings, infos)
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut c = (0usize, 0usize, 0usize);
        for f in &self.findings {
            match f.severity {
                LintSeverity::Error => c.0 += 1,
                LintSeverity::Warning => c.1 += 1,
                LintSeverity::Info => c.2 += 1,
            }
        }
        c
    }

    pub fn has_error_finding(&self) -> bool {
        self.findings
            .iter()
            .any(|f| f.severity == LintSeverity::Error)
    }

    /// (file, physical_line) → ordering rule ids flagging that
    /// invocation (SVC-002 / SVC-005 / STR-006), for §5 highlighting.
    pub fn ordering_flags(&self) -> HashMap<(String, u32), Vec<&'static str>> {
        let mut map: HashMap<(String, u32), Vec<&'static str>> = HashMap::new();
        for f in &self.findings {
            if matches!(f.rule_id, "BF-SVC-002" | "BF-SVC-005" | "BF-STR-006") {
                map.entry((f.file.clone(), f.physical_line))
                    .or_default()
                    .push(f.rule_id);
            }
        }
        map
    }

    /// Capability rows for every started (+script) executable.
    pub fn capability_rows(&self, db: &CapabilitiesDb) -> Vec<CapabilityRow> {
        build_capability_rows(&self.root, db)
    }
}

fn build_capability_rows(root: &BuildfileRoot, db: &CapabilitiesDb) -> Vec<CapabilityRow> {
    let mut rows = Vec::new();
    for node in executable_nodes(root) {
        let inv = match &node.invocation {
            Some(inv) => inv,
            None => continue, // not started by any +script
        };
        if inv.is_waitfor() {
            continue;
        }
        let entry = db.entry_for(&node.basename);
        let required: Vec<String> = entry.map(|e| e.required.clone()).unwrap_or_default();
        let declared: Vec<String> = node.attrs.abilities.clone();
        let missing: Vec<String> = required
            .iter()
            .filter(|r| !declared.iter().any(|d| d.eq_ignore_ascii_case(r)))
            .cloned()
            .collect();
        let status = match entry {
            None => CapStatus::Unknown,
            Some(_) if !missing.is_empty() => CapStatus::Missing,
            Some(_) => CapStatus::Ok,
        };
        rows.push(CapabilityRow {
            executable: node.basename.clone(),
            required,
            declared,
            missing,
            status,
            file: node.meta.file.clone(),
            physical_line: node.meta.physical_line,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::run_rules;
    use crate::parser::parse_buildfile;
    use crate::rules::RuleContext;
    use std::fs;

    fn report_for(src: &str) -> LintReport {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("r.buildfile");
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
    fn verdict_precedence() {
        // CLEAN: benign (image entries carry abilities + perms)
        let good = "\
[image]\n\
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0755 abilities=io_net,net_config,net_control]\n\
${QNX_TARGET}/usr/bin/slogger2 [uid=0 perms=0755 abilities=slog2_write]\n\
${QNX_TARGET}/usr/bin/random [perms=0755]\n\
${QNX_TARGET}/usr/bin/pipe [perms=0755]\n\
${QNX_TARGET}/bin/ksh [perms=0750]\n\
[+script]\n\
slogger2 -b 64k &\n\
waitfor /dev/slog2\n\
random\n\
pipe\n\
io-sock\n\
ksh\n";
        let r = report_for(good);
        assert_eq!(r.verdict(), Verdict::Clean, "{:?}", r.findings);
        // UNSAFE: DEP error
        let r = report_for("[+script]\nslogger &\n");
        assert_eq!(r.verdict(), Verdict::Unsafe);
        // INVALID beats UNSAFE: parse error + deprecated
        let r = report_for("%endif\n[+script]\nslogger &\n");
        assert_eq!(r.verdict(), Verdict::Invalid);
        assert!(!r.parse_errors.is_empty());
    }

    #[test]
    fn capability_rows_statuses() {
        let src = "\
[image]\n${QNX_TARGET}/usr/bin/io-sock [perms=0755 abilities=io_net]\n${QNX_TARGET}/usr/bin/slogger2 [perms=0755 abilities=slog2_write]\n\
[+script]\nslogger2 -b 1k\nio-sock\ncustom-app\n";
        let r = report_for(src);
        let db = CapabilitiesDb::builtin();
        let rows = r.capability_rows(&db);
        let get = |name: &str| rows.iter().find(|x| x.executable == name).unwrap();
        assert_eq!(get("io-sock").status, CapStatus::Missing);
        assert!(get("io-sock").missing.contains(&"net_config".to_string()));
        assert_eq!(get("slogger2").status, CapStatus::Ok);
        assert_eq!(get("custom-app").status, CapStatus::Unknown);
    }

    #[test]
    fn ordering_flags_map_lines_to_rules() {
        // io-sock before slogger2 → SVC-002 flags io-sock's line.
        let r = report_for("[+script]\nio-sock\nslogger2 -b 1k\n");
        let flags = r.ordering_flags();
        assert!(
            flags.values().any(|v| v.contains(&"BF-SVC-002")),
            "{flags:?}"
        );
    }
}
