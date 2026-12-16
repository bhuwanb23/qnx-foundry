//! Scan orchestration: discovery → dual engines → dedup.
//!
//! Files are processed in parallel with scoped threads (the
//! §6.11 Rayon pool is deferred — std threads need no new
//! dependency, per the §5.16 precedent) and merged
//! deterministically in discovery (sorted-path) order.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use crate::dedup::dedupe;
use crate::discovery::{discover, DiscoveryStats};
use crate::engine_a::EngineA;
use crate::engine_b::{guard_contexts, AstEngine, PureRustAstEngine};
use crate::patterns::all_patterns;
use crate::regions::RegionMap;
use crate::types::{Category, Finding, Pattern};

/// Options controlling a scan (§6.0 subset; filters that need
/// later sub-phases — fix-hints, watch — are not here yet).
#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Restrict to these categories (`None` = all ten).
    pub categories: Option<HashSet<Category>>,
    /// Include comment-region matches (LOW/VERY LOW confidence).
    pub include_comments: bool,
}

/// A completed scan: discovery stats + deduplicated findings.
#[derive(Debug, Clone)]
pub struct ScanReport {
    /// Scan root as given (display form).
    pub root: String,
    /// Discovery statistics (§6.1).
    pub stats: DiscoveryStats,
    /// Deduplicated findings (§6.5), deterministically ordered.
    pub findings: Vec<Finding>,
    /// Wall-clock scan duration (engines + dedup, excl. discovery
    /// I/O warmup is included — measured around the whole scan).
    pub duration_ms: u64,
}

/// Runs the full §6.1–§6.5 pipeline over `root`.
pub fn scan(root: &Path, options: &ScanOptions) -> Result<ScanReport, String> {
    let started = Instant::now();
    let discovery = discover(root)?;

    let patterns: Vec<Pattern> = all_patterns()
        .into_iter()
        .filter(|p| {
            options
                .categories
                .as_ref()
                .is_none_or(|set| set.contains(&p.category))
        })
        .collect();
    let engine_a = EngineA::new(&patterns)?;
    let engine_b = PureRustAstEngine::new(&patterns);

    let class_of: HashMap<String, crate::types::FileClass> = discovery
        .files
        .iter()
        .map(|f| (f.rel_path.clone(), f.class))
        .collect();

    // Per-file parallel scan with deterministic indexed merge.
    let raw: Vec<Finding> = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel::<(usize, Vec<Finding>)>();
        for (idx, file) in discovery.files.iter().enumerate() {
            let tx = tx.clone();
            let engine_a = &engine_a;
            let engine_b = &engine_b;
            scope.spawn(move || {
                let regions = RegionMap::classify(&file.text);
                let guards = if file.class.ast_eligible() {
                    guard_contexts(file)
                } else {
                    Vec::new()
                };
                let mut found = engine_a.scan_file(file, &regions, options.include_comments);
                // Stamp Engine A findings with the guard map
                // (Engine B stamps its own during its scan).
                for f in &mut found {
                    if let Some(g) = guards.get((f.line - 1) as usize) {
                        f.guard_context = *g;
                    }
                }
                found.extend(engine_b.scan(file, &regions));
                let _ = tx.send((idx, found));
            });
        }
        drop(tx);
        let mut slots: Vec<Vec<Finding>> = vec![Vec::new(); discovery.files.len()];
        for (idx, found) in rx {
            slots[idx] = found;
        }
        slots.into_iter().flatten().collect()
    });

    let findings = dedupe(raw, &discovery.include_graph, &class_of);
    Ok(ScanReport {
        root: root.display().to_string(),
        stats: discovery.stats,
        findings,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Severity;
    use std::fs;

    #[test]
    fn scans_fixture_tree_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("main.c"),
            "#include <sys/slog.h>\nvoid f(void){ slogf(1, \"x\"); }\n",
        )
        .unwrap();
        fs::write(tmp.path().join("boot.buildfile"), "io-pkt &\n").unwrap();
        let report = scan(tmp.path(), &ScanOptions::default()).unwrap();
        let ids: Vec<&str> = report.findings.iter().map(|f| f.pattern_id.as_str()).collect();
        assert!(ids.contains(&"MIGRATE-LOG-001"), "{ids:?}");
        assert!(ids.contains(&"MIGRATE-LOG-002"), "{ids:?}");
        assert!(ids.contains(&"MIGRATE-NET-001"), "{ids:?}");
        assert_eq!(report.stats.total_files(), 2);
        assert!(report
            .findings
            .iter()
            .all(|f| f.severity == Severity::Breaking));
    }

    #[test]
    fn category_filter_restricts_patterns() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("main.c"), "#include <sys/slog.h>\n").unwrap();
        fs::write(tmp.path().join("boot.buildfile"), "io-pkt &\n").unwrap();
        let opts = ScanOptions {
            categories: Some(HashSet::from([Category::Logging])),
            include_comments: false,
        };
        let report = scan(tmp.path(), &opts).unwrap();
        assert!(report
            .findings
            .iter()
            .all(|f| f.category == Category::Logging));
        assert_eq!(report.findings.len(), 1);
    }

    #[test]
    fn unreadable_root_errors() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(scan(&tmp.path().join("missing"), &ScanOptions::default()).is_err());
    }
}
