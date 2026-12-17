//! Scan orchestration: discovery → dual engines → dedup →
//! §6.6 confidence modifiers.
//!
//! Files are processed in parallel with scoped threads (the
//! §6.11 Rayon pool is deferred — std threads need no new
//! dependency, per the §5.16 precedent) and merged
//! deterministically in discovery (sorted-path) order.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::dedup::dedupe;
use crate::discovery::{discover, DiscoveryStats, ScannedFile};
use crate::engine_a::EngineA;
use crate::engine_b::{guard_contexts, AstEngine, PureRustAstEngine};
use crate::patterns::all_patterns;
use crate::regions::RegionMap;
use crate::types::{Category, Finding, Pattern};

/// Options controlling a scan.
#[derive(Clone, Default)]
pub struct ScanOptions {
    /// Restrict to these categories (`None` = all ten).
    pub categories: Option<HashSet<Category>>,
    /// Include comment-region matches (shown at VERY_LOW
    /// confidence, §6.6).
    pub include_comments: bool,
    /// Follow symbolic links while walking (spec 16.4.5).
    /// Default `false`: circular link structures are skipped
    /// rather than looping; opt in with CLI `--follow-links`.
    pub follow_links: bool,
    /// Optional progress callback invoked as each file completes:
    /// `(files_completed, files_total)`. Used by the CLI to drive
    /// the §6.10 `indicatif` progress bar; `None` in tests/CI.
    pub on_file_scanned: Option<Arc<dyn Fn(usize, usize) + Send + Sync>>,
}

impl fmt::Debug for ScanOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScanOptions")
            .field("categories", &self.categories)
            .field("include_comments", &self.include_comments)
            .field("follow_links", &self.follow_links)
            .field(
                "on_file_scanned",
                &self.on_file_scanned.as_ref().map(|_| "<callback>"),
            )
            .finish()
    }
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
    /// Full text of every scanned file, keyed by root-relative
    /// path (§6.7 context windows). In-memory only; renderers
    /// look snippets up here. Not part of any serialized schema.
    pub sources: HashMap<String, String>,
}

/// Scan one file with both engines (raw, pre-dedup findings).
/// Engine A findings are stamped with the guard map; Engine B
/// stamps its own. Shared by `scan()` and the §6.9 watch loop's
/// incremental re-scan.
pub(crate) fn scan_one_file(
    file: &ScannedFile,
    engine_a: &EngineA,
    engine_b: &PureRustAstEngine,
    include_comments: bool,
) -> Vec<Finding> {
    let regions = RegionMap::classify(&file.text);
    let guards = if file.class.ast_eligible() {
        guard_contexts(file)
    } else {
        Vec::new()
    };
    let mut found = engine_a.scan_file(file, &regions, include_comments);
    for f in &mut found {
        if let Some(g) = guards.get((f.line - 1) as usize) {
            f.guard_context = *g;
        }
    }
    found.extend(engine_b.scan(file, &regions));
    found
}

/// Runs the full §6.1–§6.6 pipeline over `root`.
pub fn scan(root: &Path, options: &ScanOptions) -> Result<ScanReport, String> {
    let started = Instant::now();
    let discovery = discover(root, options.follow_links)?;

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
    let progress = options.on_file_scanned.clone();
    let completed = AtomicUsize::new(0);
    let total_files = discovery.files.len();
    let raw: Vec<Finding> = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel::<(usize, Vec<Finding>)>();
        for (idx, file) in discovery.files.iter().enumerate() {
            let tx = tx.clone();
            let engine_a = &engine_a;
            let engine_b = &engine_b;
            let progress = progress.as_ref();
            let completed = &completed;
            scope.spawn(move || {
                let found =
                    scan_one_file(file, engine_a, engine_b, options.include_comments);
                let _ = tx.send((idx, found));
                if let Some(cb) = progress {
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    cb(done, total_files);
                }
            });
        }
        drop(tx);
        let mut slots: Vec<Vec<Finding>> = vec![Vec::new(); discovery.files.len()];
        for (idx, found) in rx {
            slots[idx] = found;
        }
        slots.into_iter().flatten().collect()
    });

    // §6.5 dedup, then §6.6 confidence modifiers on the final set.
    let findings = crate::modifiers::apply(dedupe(raw, &discovery.include_graph, &class_of));
    let sources: HashMap<String, String> = discovery
        .files
        .iter()
        .map(|f| (f.rel_path.clone(), f.text.clone()))
        .collect();
    Ok(ScanReport {
        root: root.display().to_string(),
        stats: discovery.stats,
        findings,
        duration_ms: started.elapsed().as_millis() as u64,
        sources,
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
            ..ScanOptions::default()
        };
        let report = scan(tmp.path(), &opts).unwrap();
        assert!(report
            .findings
            .iter()
            .all(|f| f.category == Category::Logging));
        assert_eq!(report.findings.len(), 1);
    }

    #[test]
    fn sources_are_populated_for_context_windows() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("main.c"), "void f(void){ slogf(1, \"x\"); }\n").unwrap();
        let report = scan(tmp.path(), &ScanOptions::default()).unwrap();
        let text = report.sources.get("main.c").expect("source text kept");
        assert!(text.contains("slogf"));
    }

    #[test]
    fn guard_modifiers_apply_end_to_end() {
        use crate::types::{Confidence, GuardContext};
        let tmp = tempfile::tempdir().unwrap();
        // Unguarded slogf: base confidence (HIGH, Engine B call).
        // #ifdef __QNX__ slogf: upgraded (already HIGH — clamps).
        // #if 0 slogf: suppressed entirely (§6.6).
        // #ifndef __QNX__ syslog: downgraded two levels.
        fs::write(
            tmp.path().join("main.c"),
            concat!(
                "void a(void){ slogf(1, \"x\"); }\n",
                "#ifdef __QNX__\n",
                "void b(void){ slogf(1, \"x\"); }\n",
                "#endif\n",
                "#if 0\n",
                "void c(void){ slogf(1, \"x\"); }\n",
                "#endif\n",
                "#ifndef __QNX__\n",
                "void d(void){ syslog(1, \"x\"); }\n",
                "#endif\n",
            ),
        )
        .unwrap();
        let report = scan(tmp.path(), &ScanOptions::default()).unwrap();
        let at = |line: u32| {
            report
                .findings
                .iter()
                .find(|f| f.file == "main.c" && f.line == line)
        };
        let plain = at(1).expect("unguarded finding present");
        assert_eq!(plain.pattern_id, "MIGRATE-LOG-002");
        assert_eq!(plain.confidence, Confidence::High);
        let guarded = at(3).expect("ifdef-guarded finding present");
        assert_eq!(guarded.pattern_id, "MIGRATE-LOG-002");
        assert_eq!(guarded.confidence, Confidence::High, "upgrade clamps at HIGH");
        assert_eq!(guarded.guard_context, GuardContext::IfdefQnx);
        assert!(at(6).is_none(), "#if 0 finding must be suppressed");
        let linux_side = at(9).expect("ifndef-guarded finding present");
        assert_eq!(linux_side.pattern_id, "MIGRATE-LOG-003");
        assert_eq!(
            linux_side.confidence,
            Confidence::Medium,
            "HIGH downgraded two levels under #ifndef __QNX__"
        );
    }

    #[test]
    fn unreadable_root_errors() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(scan(&tmp.path().join("missing"), &ScanOptions::default()).is_err());
    }
}
