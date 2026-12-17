//! §6.5 — finding deduplication & ranking.
//!
//! Four steps: (1) location normalization to scan-root-relative
//! paths with 1-indexed positions, (2) intra-location preference
//! — Engine B over Engine A, then highest severity, then lowest
//! pattern number — with losers recorded as `co_located_patterns`,
//! (3) header-cascade annotation from the §6.1 include graph, and
//! (4) cross-category retention: different categories at one
//! location are legitimate separate findings, while same-category
//! duplicates are absorbed unless they carry distinct AST node
//! kinds (genuinely distinct problems on one line).

use std::collections::{HashMap, HashSet};

use crate::discovery::IncludeGraph;
use crate::types::{Category, Engine, FileClass, Finding};

/// Runs the full §6.5 pipeline over raw engine findings.
pub fn dedupe(
    mut findings: Vec<Finding>,
    graph: &IncludeGraph,
    class_of: &HashMap<String, FileClass>,
) -> Vec<Finding> {
    // Step 1: normalization (engines already emit root-relative
    // paths and 1-indexed positions; unify separators defensively
    // and establish the deterministic input order).
    for f in &mut findings {
        f.file = f.file.replace('\\', "/");
    }
    findings.sort_by(|a, b| {
        (a.file.as_str(), a.line, a.col, a.pattern_id.as_str())
            .cmp(&(b.file.as_str(), b.line, b.col, b.pattern_id.as_str()))
    });

    // Steps 2+4: cluster overlapping same-line findings, then
    // resolve per category (cross-category findings retained).
    let mut retained: Vec<Finding> = Vec::new();
    for cluster in clusters(&findings) {
        resolve_cluster(cluster, &mut retained);
    }

    // Step 3: header-cascade annotation.
    for f in &mut retained {
        if class_of.get(&f.file) == Some(&FileClass::Header) {
            f.header_cascade_count = graph.source_includer_count(&f.file, class_of);
        } else {
            f.header_cascade_count = 0;
        }
    }

    retained.sort_by(|a, b| {
        (a.file.as_str(), a.line, a.col, a.category.code(), a.pattern_id.as_str())
            .cmp(&(b.file.as_str(), b.line, b.col, b.category.code(), b.pattern_id.as_str()))
    });
    retained
}

fn span_end(f: &Finding) -> u32 {
    f.col + (f.matched_text.chars().count() as u32).max(1)
}

/// Groups findings whose (file, line, column span) overlap into
/// clusters, preserving the sorted input order.
fn clusters(findings: &[Finding]) -> Vec<Vec<Finding>> {
    let mut out: Vec<Vec<Finding>> = Vec::new();
    for f in findings {
        let overlaps_last = out.last().is_some_and(|cluster: &Vec<Finding>| {
            let first = &cluster[0];
            first.file == f.file
                && first.line == f.line
                && f.col < cluster.iter().map(span_end).max().unwrap_or(0)
                && first.col < span_end(f)
        });
        if overlaps_last {
            out.last_mut().expect("checked").push(f.clone());
        } else {
            out.push(vec![f.clone()]);
        }
    }
    out
}

fn pattern_num(f: &Finding) -> u32 {
    f.pattern_id
        .rsplit('-')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(u32::MAX)
}

/// Preference order (§6.5 step 2): Engine B first, then higher
/// severity, then lower pattern number. Returns true when `a`
/// should be retained over `b`.
fn preferred_over(a: &Finding, b: &Finding) -> bool {
    let rank = |f: &Finding| match f.engine {
        Engine::B => 1u8,
        Engine::A => 0u8,
    };
    (rank(a), a.severity.rank(), std::cmp::Reverse(pattern_num(a)))
        > (rank(b), b.severity.rank(), std::cmp::Reverse(pattern_num(b)))
}

fn resolve_cluster(cluster: Vec<Finding>, retained: &mut Vec<Finding>) {
    if cluster.len() == 1 {
        retained.push(cluster.into_iter().next().expect("len 1"));
        return;
    }
    // Partition by category (step 4: cross-category retained).
    let mut by_category: Vec<(Category, Vec<Finding>)> = Vec::new();
    for f in cluster {
        match by_category.iter_mut().find(|(c, _)| *c == f.category) {
            Some((_, group)) => group.push(f),
            None => by_category.push((f.category, vec![f])),
        }
    }
    for (_, mut group) in by_category {
        if group.len() == 1 {
            retained.push(group.into_iter().next().expect("len 1"));
            continue;
        }
        // Same pattern double-fire (dual-engine AB patterns)
        // always collapses; distinct node kinds on one line are
        // retained as separate findings (step 4 exception).
        let all_same_pattern = group.iter().all(|f| f.pattern_id == group[0].pattern_id);
        let distinct_node_kinds = {
            let mut seen: HashSet<&str> = HashSet::new();
            group.iter().all(|f| match &f.node_kind {
                Some(k) => seen.insert(k.as_str()),
                None => false,
            })
        };
        if distinct_node_kinds && !all_same_pattern {
            retained.extend(group);
            continue;
        }
        // Winner by step-2 preference; losers absorbed (skipping
        // the winner's own ID for dual-engine collapses).
        let winner_idx = (0..group.len())
            .max_by(|&i, &j| {
                if preferred_over(&group[i], &group[j]) {
                    std::cmp::Ordering::Greater
                } else if preferred_over(&group[j], &group[i]) {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .expect("non-empty group");
        let mut winner = group.remove(winner_idx);
        let mut absorbed: Vec<String> = group
            .iter()
            .map(|f| f.pattern_id.clone())
            .filter(|id| id != &winner.pattern_id)
            .collect();
        absorbed.sort();
        absorbed.dedup();
        winner.co_located_patterns.extend(absorbed);
        winner.co_located_patterns.sort();
        retained.push(winner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Confidence, GuardContext, Severity};

    #[allow(clippy::too_many_arguments)]
    fn finding(
        id: &str,
        cat: Category,
        sev: Severity,
        engine: Engine,
        line: u32,
        col: u32,
        matched: &str,
        node_kind: Option<&str>,
    ) -> Finding {
        Finding {
            pattern_id: id.into(),
            category: cat,
            severity: sev,
            confidence: Confidence::High,
            engine,
            file: "src/x.c".into(),
            line,
            col,
            matched_text: matched.into(),
            node_kind: node_kind.map(str::to_string),
            guard_context: GuardContext::None,
            co_located_patterns: Vec::new(),
            header_cascade_count: 0,
            review_required: false,
        }
    }

    fn no_graph() -> (IncludeGraph, HashMap<String, FileClass>) {
        (
            IncludeGraph::default(),
            HashMap::from([("src/x.c".to_string(), FileClass::Source)]),
        )
    }

    #[test]
    fn engine_b_wins_and_loser_is_co_located() {
        let (graph, classes) = no_graph();
        let raw = vec![
            finding("MIGRATE-NET-005", Category::Net, Severity::Breaking, Engine::A, 3, 5, "npt_register", None),
            finding("MIGRATE-NET-005", Category::Net, Severity::Breaking, Engine::B, 3, 5, "npt_register", Some("call_expression")),
            finding("MIGRATE-NET-001", Category::Net, Severity::Breaking, Engine::A, 3, 5, "npt_register_extra", None),
        ];
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].engine, Engine::B);
        assert_eq!(out[0].pattern_id, "MIGRATE-NET-005");
        // NET-001 absorbed; NET-005's own dual-engine twin is not
        // listed against itself.
        assert_eq!(out[0].co_located_patterns, vec!["MIGRATE-NET-001".to_string()]);
    }

    #[test]
    fn severity_then_lowest_number_preference() {
        let (graph, classes) = no_graph();
        let raw = vec![
            finding("MIGRATE-MISC-007", Category::Misc, Severity::Warning, Engine::A, 1, 1, "spawnl", None),
            finding("MIGRATE-MISC-001", Category::Misc, Severity::Breaking, Engine::A, 1, 1, "spawnl", None),
            finding("MIGRATE-MISC-003", Category::Misc, Severity::Breaking, Engine::A, 1, 1, "spawnl", None),
        ];
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 1, "{out:?}");
        // Breaking beats Warning; between the two Breaking, lowest number wins.
        assert_eq!(out[0].pattern_id, "MIGRATE-MISC-001");
        assert_eq!(
            out[0].co_located_patterns,
            vec!["MIGRATE-MISC-003".to_string(), "MIGRATE-MISC-007".to_string()]
        );
    }

    #[test]
    fn cross_category_findings_both_retained() {
        let (graph, classes) = no_graph();
        let raw = vec![
            finding("MIGRATE-LOG-002", Category::Logging, Severity::Breaking, Engine::B, 7, 3, "slogf", Some("call_expression")),
            finding("MIGRATE-MISC-002", Category::Misc, Severity::Info, Engine::B, 7, 3, "slogf", Some("call_expression")),
        ];
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn distinct_node_kinds_same_category_both_retained() {
        let (graph, classes) = no_graph();
        let raw = vec![
            finding("MIGRATE-LOG-002", Category::Logging, Severity::Breaking, Engine::B, 9, 1, "slogf", Some("call_expression")),
            finding("MIGRATE-LOG-004", Category::Logging, Severity::Breaking, Engine::B, 9, 1, "SLOG_DEBUG", Some("identifier")),
        ];
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn non_overlapping_same_line_both_retained() {
        let (graph, classes) = no_graph();
        let raw = vec![
            finding("MIGRATE-LOG-002", Category::Logging, Severity::Breaking, Engine::B, 9, 1, "slogf", Some("call_expression")),
            finding("MIGRATE-LOG-003", Category::Logging, Severity::Warning, Engine::B, 9, 40, "syslog", Some("call_expression")),
        ];
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn ten_patterns_one_line_collapse_to_one() {
        // §5.18-style DoD shape: 10 patterns at one location →
        // exactly one retained, nine co-located annotations.
        let (graph, classes) = no_graph();
        let raw: Vec<Finding> = (1..=10)
            .map(|n| {
                finding(
                    &format!("MIGRATE-MISC-{n:03}"),
                    Category::Misc,
                    Severity::Breaking,
                    Engine::A,
                    4,
                    2,
                    "target",
                    None,
                )
            })
            .collect();
        let out = dedupe(raw, &graph, &classes);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].pattern_id, "MIGRATE-MISC-001");
        assert_eq!(out[0].co_located_patterns.len(), 9);
    }

    #[test]
    fn header_cascade_count_from_include_graph() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..5 {
            std::fs::write(
                tmp.path().join(format!("s{i}.c")),
                "#include \"shared.h\"\nint x;\n",
            )
            .unwrap();
        }
        std::fs::write(tmp.path().join("shared.h"), "#pragma once\nint shared;\n").unwrap();
        std::fs::write(tmp.path().join("lonely.h"), "#pragma once\nint lonely;\n").unwrap();
        let disc = crate::discovery::discover(tmp.path(), false).unwrap();
        let class_of: HashMap<String, FileClass> = disc
            .files
            .iter()
            .map(|f| (f.rel_path.clone(), f.class))
            .collect();
        let raw = vec![
            Finding {
                file: "shared.h".into(),
                ..finding("MIGRATE-LOG-004", Category::Logging, Severity::Breaking, Engine::B, 2, 1, "SLOG_DEBUG", Some("identifier"))
            },
            Finding {
                file: "lonely.h".into(),
                ..finding("MIGRATE-LOG-004", Category::Logging, Severity::Breaking, Engine::B, 2, 1, "SLOG_DEBUG", Some("identifier"))
            },
            Finding {
                file: "s0.c".into(),
                ..finding("MIGRATE-LOG-002", Category::Logging, Severity::Breaking, Engine::B, 1, 1, "slogf", Some("call_expression"))
            },
        ];
        let out = dedupe(raw, &disc.include_graph, &class_of);
        let shared = out.iter().find(|f| f.file == "shared.h").unwrap();
        assert_eq!(shared.header_cascade_count, 5);
        let lonely = out.iter().find(|f| f.file == "lonely.h").unwrap();
        assert_eq!(lonely.header_cascade_count, 0);
        let src = out.iter().find(|f| f.file == "s0.c").unwrap();
        assert_eq!(src.header_cascade_count, 0, "cascade applies to headers only");
    }
}
