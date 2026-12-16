//! §6.2 Engine A — regex pattern scanner.
//!
//! Patterns are grouped by file class and compiled into one
//! `RegexSet` per class at scan start (§6.2): each line is tested
//! against every applicable pattern in a single pass, and
//! per-pattern detail extraction (all occurrences) runs only for
//! lines whose pattern index matched. Match scope is enforced
//! against the [`crate::regions::RegionMap`]; context-confirmation
//! regexes gate patterns like NET-007. Comment-region matches are
//! suppressed unless comments are included, and then downgraded
//! (severity one step, confidence VERY LOW — §6.6 base table).

use std::collections::HashMap;

use regex::{Regex, RegexSet};

use crate::discovery::ScannedFile;
use crate::regions::{Region, RegionMap};
use crate::types::{
    Confidence, Engine, FileClass, Finding, GuardContext, MatchScope, Pattern, Severity,
};

struct ClassEngine {
    patterns: Vec<Pattern>,
    set: RegexSet,
    regexes: Vec<Regex>,
    confirmations: Vec<Option<Regex>>,
}

/// Engine A scanner. Build once per scan with [`EngineA::new`].
pub struct EngineA {
    by_class: HashMap<FileClass, ClassEngine>,
}

impl EngineA {
    /// Compiles per-class pattern sets from the database.
    /// Patterns whose engine includes A participate.
    pub fn new(patterns: &[Pattern]) -> Result<EngineA, String> {
        let mut by_class: HashMap<FileClass, ClassEngine> = HashMap::new();
        for class in FileClass::ALL {
            let pats: Vec<Pattern> = patterns
                .iter()
                .filter(|p| {
                    p.regex.is_some()
                        && p.file_categories.contains(&class)
                        && matches!(
                            p.engine,
                            crate::types::EngineKind::A | crate::types::EngineKind::AB
                        )
                })
                .cloned()
                .collect();
            if pats.is_empty() {
                continue;
            }
            let mut regex_strs: Vec<&str> = Vec::with_capacity(pats.len());
            let mut regexes: Vec<Regex> = Vec::with_capacity(pats.len());
            let mut confirmations: Vec<Option<Regex>> = Vec::with_capacity(pats.len());
            for p in &pats {
                let src = p.regex.expect("filtered above");
                let re = Regex::new(src)
                    .map_err(|e| format!("pattern {} has invalid regex: {e}", p.id))?;
                regex_strs.push(src);
                regexes.push(re);
                confirmations.push(match p.context_confirmation {
                    Some((csrc, _)) => Some(
                        Regex::new(csrc).map_err(|e| {
                            format!("pattern {} has invalid confirmation regex: {e}", p.id)
                        })?,
                    ),
                    None => None,
                });
            }
            let set = RegexSet::new(regex_strs)
                .map_err(|e| format!("failed to compile RegexSet for {class:?}: {e}"))?;
            by_class.insert(
                class,
                ClassEngine {
                    patterns: pats,
                    set,
                    regexes,
                    confirmations,
                },
            );
        }
        Ok(EngineA { by_class })
    }

    /// Scans one file. Findings carry `GuardContext::None` here;
    /// `scan.rs` stamps the guard map afterwards (§6.2/§6.6 seam).
    pub fn scan_file(
        &self,
        file: &ScannedFile,
        regions: &RegionMap,
        include_comments: bool,
    ) -> Vec<Finding> {
        let Some(class_engine) = self.by_class.get(&file.class) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (line_idx, line) in file.lines().enumerate() {
            let line_start = file.line_starts[line_idx] as usize;
            for pat_idx in class_engine.set.matches(line).iter() {
                let pattern = &class_engine.patterns[pat_idx];
                let regex = &class_engine.regexes[pat_idx];
                for m in regex.find_iter(line) {
                    let matched = m.as_str().trim();
                    if matched.is_empty() {
                        continue;
                    }
                    let byte_off = line_start + m.start();
                    let region = regions.region_at(byte_off);
                    let in_comment = region.is_comment();
                    if in_comment && !include_comments {
                        continue;
                    }
                    if !scope_allows(pattern.scope, region) {
                        continue;
                    }
                    if let Some((_, radius)) = pattern.context_confirmation {
                        let confirm = class_engine.confirmations[pat_idx]
                            .as_ref()
                            .expect("built in new()");
                        if !context_confirmed(file, confirm, line_idx, radius) {
                            continue;
                        }
                    }
                    let (severity, confidence) = if in_comment {
                        (downgrade(pattern.severity), Confidence::VeryLow)
                    } else {
                        (pattern.severity, engine_a_confidence(pattern))
                    };
                    let (line1, col1) = line_col(file, byte_off);
                    out.push(Finding {
                        pattern_id: pattern.id.to_string(),
                        category: pattern.category,
                        severity,
                        confidence,
                        engine: Engine::A,
                        file: file.rel_path.clone(),
                        line: line1,
                        col: col1,
                        matched_text: matched.to_string(),
                        node_kind: None,
                        guard_context: GuardContext::None,
                        co_located_patterns: Vec::new(),
                        header_cascade_count: 0,
                        review_required: false,
                    });
                }
            }
        }
        out
    }
}

fn scope_allows(scope: MatchScope, region: Region) -> bool {
    match scope {
        MatchScope::CodeRegion => region == Region::Code,
        MatchScope::StringLiteral => region == Region::StrLit,
        MatchScope::CommentRegion => region.is_comment(),
        MatchScope::FullFile | MatchScope::Any => true,
    }
}

fn downgrade(severity: Severity) -> Severity {
    match severity {
        Severity::Breaking => Severity::Warning,
        Severity::Warning | Severity::Info => severity,
    }
}

/// Engine A confidence: the DB base value, capped at MEDIUM for
/// dual-engine patterns (Engine B is authoritative there — §6.6).
fn engine_a_confidence(pattern: &Pattern) -> Confidence {
    if pattern.engine == crate::types::EngineKind::AB {
        match pattern.base_confidence {
            Confidence::High | Confidence::MediumHigh => Confidence::Medium,
            other => other,
        }
    } else {
        pattern.base_confidence
    }
}

/// Context confirmation: a radius of 1_000_000 in the DB means
/// "anywhere in the file" (NET-007's codebase-level io-pkt check).
fn context_confirmed(file: &ScannedFile, confirm: &Regex, line_idx: usize, radius: usize) -> bool {
    if radius >= 1_000_000 {
        return confirm.is_match(&file.text);
    }
    let lo = line_idx.saturating_sub(radius);
    let hi = (line_idx + radius).min(file.line_count().saturating_sub(1));
    (lo..=hi).any(|i| file.line(i).is_some_and(|l| confirm.is_match(l)))
}

/// 1-indexed (line, col) for a byte offset. Column is byte-based.
pub fn line_col(file: &ScannedFile, byte_off: usize) -> (u32, u32) {
    let line_idx = match file
        .line_starts
        .binary_search(&(byte_off as u32))
    {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let col = byte_off - file.line_starts[line_idx] as usize;
    ((line_idx + 1) as u32, (col + 1) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::ScannedFile;
    use crate::patterns::all_patterns;
    use crate::types::{EngineKind, FileClass};

    fn make_file(rel: &str, class: FileClass, text: &str) -> ScannedFile {
        let mut starts = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push((i + 1) as u32);
            }
        }
        if starts.len() > 1 && *starts.last().unwrap() as usize == text.len() {
            starts.pop();
        }
        ScannedFile {
            rel_path: rel.into(),
            abs_path: rel.into(),
            class,
            text: text.into(),
            line_starts: starts,
        }
    }

    #[test]
    fn engine_a_finds_io_pkt_in_buildfile() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let file = make_file(
            "image.buildfile",
            FileClass::QnxBuildfile,
            "[image]\nio-pkt -ptcpip &\nlibc.so.5\n",
        );
        let regions = RegionMap::classify(&file.text);
        let findings = engine.scan_file(&file, &regions, false);
        let ids: Vec<&str> = findings.iter().map(|f| f.pattern_id.as_str()).collect();
        assert!(ids.contains(&"MIGRATE-NET-001"), "{ids:?}");
        assert!(ids.contains(&"MIGRATE-LIBC-001"), "{ids:?}");
        let net = findings.iter().find(|f| f.pattern_id == "MIGRATE-NET-001").unwrap();
        assert_eq!(net.severity, Severity::Breaking);
        assert_eq!(net.line, 2);
        assert_eq!(net.matched_text, "io-pkt");
    }

    #[test]
    fn comment_matches_suppressed_then_downgraded() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let file = make_file(
            "src/x.c",
            FileClass::Source,
            "int a; // mentions libc.so.5 in docs\nchar *s = \"libc.so.5\";\n",
        );
        let regions = RegionMap::classify(&file.text);
        let no_comments = engine.scan_file(&file, &regions, false);
        // Only the string-literal occurrence survives.
        assert_eq!(
            no_comments
                .iter()
                .filter(|f| f.pattern_id == "MIGRATE-LIBC-001")
                .count(),
            1
        );
        let with_comments = engine.scan_file(&file, &regions, true);
        let comment_hit = with_comments
            .iter()
            .find(|f| f.pattern_id == "MIGRATE-LIBC-001" && f.line == 1)
            .expect("comment occurrence kept when include_comments");
        assert_eq!(comment_hit.severity, Severity::Warning, "downgraded");
        assert_eq!(comment_hit.confidence, Confidence::VeryLow);
    }

    #[test]
    fn string_scope_requires_string_region() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let file = make_file(
            "src/net.c",
            FileClass::Source,
            "char *p = \"/net/remotenode/dev/ser1\";\nchar *q = other/net/path;\n// \"/net/commented\"\n",
        );
        let regions = RegionMap::classify(&file.text);
        let findings = engine.scan_file(&file, &regions, true);
        let hits: Vec<&Finding> = findings
            .iter()
            .filter(|f| f.pattern_id == "MIGRATE-QNET-003")
            .collect();
        assert_eq!(hits.len(), 1, "{findings:?}");
        assert_eq!(hits[0].line, 1);
    }

    #[test]
    fn context_confirmation_gates_net_007() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let no_ctx = make_file("boot.sh", FileClass::Script, "ifconfig en0 up\n");
        let regions = RegionMap::classify(&no_ctx.text);
        let findings = engine.scan_file(&no_ctx, &regions, false);
        assert!(
            findings.iter().all(|f| f.pattern_id != "MIGRATE-NET-007"),
            "ifconfig without io-pkt anywhere must not fire: {findings:?}"
        );
        let with_ctx = make_file(
            "boot.sh",
            FileClass::Script,
            "io-pkt &\nifconfig en0 up\n",
        );
        let regions = RegionMap::classify(&with_ctx.text);
        let findings = engine.scan_file(&with_ctx, &regions, false);
        assert!(
            findings.iter().any(|f| f.pattern_id == "MIGRATE-NET-007"),
            "{findings:?}"
        );
    }

    #[test]
    fn code_region_scope_excludes_strings_for_net_005() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let file = make_file(
            "src/n.c",
            FileClass::Source,
            "char *s = \"npt_register\";\nint npt_register(void);\n",
        );
        let regions = RegionMap::classify(&file.text);
        let findings = engine.scan_file(&file, &regions, false);
        let hits: Vec<&Finding> = findings
            .iter()
            .filter(|f| f.pattern_id == "MIGRATE-NET-005")
            .collect();
        assert_eq!(hits.len(), 1, "only the code-region hit: {findings:?}");
        assert_eq!(hits[0].line, 2);
        assert_eq!(hits[0].confidence, Confidence::Medium, "AB cap for Engine A");
    }

    #[test]
    fn procnto_token_boundaries() {
        let engine = EngineA::new(&all_patterns()).unwrap();
        let file = make_file(
            "image.buildfile",
            FileClass::QnxBuildfile,
            "procnto-smp-instr -x\nprocnto-smp &\nprocnto &\n",
        );
        let regions = RegionMap::classify(&file.text);
        let findings = engine.scan_file(&file, &regions, false);
        let p1: Vec<u32> = findings
            .iter()
            .filter(|f| f.pattern_id == "MIGRATE-PROC-001")
            .map(|f| f.line)
            .collect();
        let p2: Vec<u32> = findings
            .iter()
            .filter(|f| f.pattern_id == "MIGRATE-PROC-002")
            .map(|f| f.line)
            .collect();
        assert_eq!(p1, vec![3], "{findings:?}");
        assert_eq!(p2, vec![2], "{findings:?}");
        // Sanity: NET-005 pattern exists in DB with AB engine.
        let pats = all_patterns();
        let net005 = pats.iter().find(|p| p.id == "MIGRATE-NET-005").unwrap();
        assert_eq!(net005.engine, EngineKind::AB);
    }
}
