//! §6.9 — watch mode: incremental re-scan over a polling loop.
//!
//! Change detection uses periodic `stat` polling (500 ms default)
//! rather than OS notification APIs, for host portability
//! (Linux/macOS/Windows). Only changed or newly added files are
//! re-scanned by the engines; unchanged files keep their cached
//! raw findings. That is exact, not an approximation: dedup is
//! intra-file (§6.5 steps 2/4) and the only cross-file effect is
//! step 3's header-cascade annotation (and the include graph),
//! which is rebuilt from a fresh discovery on every work cycle
//! before `dedupe` re-runs over the merged raw set. §6.6 modifiers
//! re-apply to the merged set each cycle.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use crate::dedup::dedupe;
use crate::discovery::{discover, ScannedFile};
use crate::engine_a::EngineA;
use crate::engine_b::PureRustAstEngine;
use crate::modifiers;
use crate::patterns::all_patterns;
use crate::scan::{scan_one_file, ScanOptions, ScanReport};
use crate::types::{Finding, Severity};

/// Per-file change stamp compared across poll ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    /// Last-modified time, when the platform reports one.
    pub modified: Option<SystemTime>,
    /// File length in bytes.
    pub len: u64,
}

/// Result of comparing two snapshots (root-relative paths).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SnapshotDiff {
    /// Present in both, stamp changed.
    pub changed: Vec<String>,
    /// Only in the new snapshot.
    pub added: Vec<String>,
    /// Only in the old snapshot.
    pub removed: Vec<String>,
}

impl SnapshotDiff {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }
}

/// Compare two stamp snapshots.
pub fn diff_snapshots(
    old: &HashMap<String, FileStamp>,
    new: &HashMap<String, FileStamp>,
) -> SnapshotDiff {
    let mut diff = SnapshotDiff::default();
    for (path, stamp) in new {
        match old.get(path) {
            None => diff.added.push(path.clone()),
            Some(prev) if prev != stamp => diff.changed.push(path.clone()),
            _ => {}
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            diff.removed.push(path.clone());
        }
    }
    diff.changed.sort();
    diff.added.sort();
    diff.removed.sort();
    diff
}

/// Findings present before but not after (`resolved`), and vice
/// versa (`introduced`), as multiset differences keyed by
/// `(file, pattern_id, line, col, matched_text)`.
#[derive(Debug, Clone, Default)]
pub struct Delta {
    pub resolved: Vec<Finding>,
    pub introduced: Vec<Finding>,
}

fn finding_key(f: &Finding) -> (String, String, u32, u32, String) {
    (
        f.file.clone(),
        f.pattern_id.clone(),
        f.line,
        f.col,
        f.matched_text.clone(),
    )
}

/// Multiset delta between two finding sets (order preserved).
pub fn compute_delta(prev: &[Finding], next: &[Finding]) -> Delta {
    fn excess<'a>(a: &'a [Finding], b: &'a [Finding]) -> Vec<Finding> {
        let mut counts: HashMap<(String, String, u32, u32, String), usize> = HashMap::new();
        for f in b {
            *counts.entry(finding_key(f)).or_insert(0) += 1;
        }
        let mut out = Vec::new();
        for f in a {
            let key = finding_key(f);
            match counts.get_mut(&key) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                }
                _ => out.push(f.clone()),
            }
        }
        out
    }
    Delta {
        resolved: excess(prev, next),
        introduced: excess(next, prev),
    }
}

/// Session progress (§6.9): per-severity counts at session start
/// vs now. Counts respect the severity floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionProgress {
    pub breaking_start: usize,
    pub breaking_now: usize,
    pub warning_start: usize,
    pub warning_now: usize,
    pub info_start: usize,
    pub info_now: usize,
}

fn severity_counts(findings: &[Finding], min: Severity) -> (usize, usize, usize) {
    let (mut b, mut w, mut i) = (0, 0, 0);
    for f in findings {
        if f.severity.rank() < min.rank() {
            continue;
        }
        match f.severity {
            Severity::Breaking => b += 1,
            Severity::Warning => w += 1,
            Severity::Info => i += 1,
        }
    }
    (b, w, i)
}

impl SessionProgress {
    /// Snapshot session-start counts from an initial finding set.
    pub fn new(findings: &[Finding], min_severity: Severity) -> SessionProgress {
        let (b, w, i) = severity_counts(findings, min_severity);
        SessionProgress {
            breaking_start: b,
            breaking_now: b,
            warning_start: w,
            warning_now: w,
            info_start: i,
            info_now: i,
        }
    }

    /// Refresh the "now" counts from the latest finding set.
    pub fn refresh(&mut self, findings: &[Finding], min_severity: Severity) {
        let (b, w, i) = severity_counts(findings, min_severity);
        self.breaking_now = b;
        self.warning_now = w;
        self.info_now = i;
    }

    /// Resolved fraction for a severity: `(start − now) / start`.
    /// A zero start counts as fully resolved (nothing to do).
    pub fn fraction(&self, sev: Severity) -> f64 {
        let (start, now) = match sev {
            Severity::Breaking => (self.breaking_start, self.breaking_now),
            Severity::Warning => (self.warning_start, self.warning_now),
            Severity::Info => (self.info_start, self.info_now),
        };
        if start == 0 {
            1.0
        } else {
            ((start as f64 - now as f64) / start as f64).clamp(0.0, 1.0)
        }
    }
}

/// One watch-loop emission: a full report plus how it differs
/// from the previous cycle and where the session stands.
#[derive(Debug, Clone)]
pub struct WatchEvent {
    /// Monotonic cycle counter (0 = initial scan).
    pub cycle: usize,
    /// Current full report (post-dedup, post-modifiers).
    pub report: ScanReport,
    /// Findings resolved/introduced this cycle (empty at cycle 0).
    pub delta: Delta,
    /// Session progress vs the initial scan.
    pub progress: SessionProgress,
}

fn progress_bar(fraction: f64, width: usize) -> String {
    let filled = (fraction * width as f64).round() as usize;
    let filled = filled.min(width);
    let mut s = String::with_capacity(width * 3);
    for _ in 0..filled {
        s.push('█');
    }
    for _ in filled..width {
        s.push('░');
    }
    s
}

fn signed_delta(start: usize, now: usize) -> String {
    let d = now as i64 - start as i64;
    if d == 0 {
        "=".to_string()
    } else {
        format!("{d:+}")
    }
}

/// Render a watch event as a fixed 5-line block. With
/// `in_place` (TTY) and not `first`, the block starts with an
/// ANSI cursor-up so it overwrites the previous block in place;
/// otherwise it is plain appended text (scripts/tests).
pub fn format_event(event: &WatchEvent, first: bool, in_place: bool) -> String {
    let p = &event.progress;
    let mut lines: Vec<String> = Vec::with_capacity(5);
    lines.push(format!(
        "Session progress: 🔴 {} → {} ({})   🟡 {} → {} ({})   🟢 {} → {} ({})",
        p.breaking_start,
        p.breaking_now,
        signed_delta(p.breaking_start, p.breaking_now),
        p.warning_start,
        p.warning_now,
        signed_delta(p.warning_start, p.warning_now),
        p.info_start,
        p.info_now,
        signed_delta(p.info_start, p.info_now)
    ));
    for (sev, label) in [
        (Severity::Breaking, "BREAKING"),
        (Severity::Warning, "WARNING"),
        (Severity::Info, "INFO"),
    ] {
        let frac = p.fraction(sev);
        lines.push(format!(
            "[{}] {}: {}% resolved",
            progress_bar(frac, 16),
            label,
            (frac * 100.0) as u32
        ));
    }
    lines.push(format!(
        "Resolved: {} · Introduced: {}",
        event.delta.resolved.len(),
        event.delta.introduced.len()
    ));
    if in_place && !first {
        let mut out = format!("\x1b[{}A", lines.len());
        for line in &lines {
            out.push_str(line);
            out.push_str("\x1b[K\n");
        }
        out
    } else {
        let mut out = String::new();
        for line in &lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

/// Names-only recursive walk producing the stamp snapshot used
/// for poll diffs. Mirrors discovery's traversal options
/// (ignore files honored, `.git` skipped, symlink following per
/// `ScanOptions::follow_links`, default false per spec 16.4.5)
/// without reading file contents.
fn walk_stamps(root: &Path, follow_links: bool) -> HashMap<String, FileStamp> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut walk = ignore::WalkBuilder::new(&canonical);
    walk.follow_links(follow_links)
        .hidden(false)
        .require_git(false)
        .add_custom_ignore_filename(".foundryignore")
        .filter_entry(|e| {
            !(e.file_name() == ".git" && e.path().is_dir())
        });
    let mut stamps = HashMap::new();
    for entry in walk.build() {
        let Ok(entry) = entry else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&canonical) else {
            continue;
        };
        let rel_key = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        stamps.insert(
            rel_key,
            FileStamp {
                modified: meta.modified().ok(),
                len: meta.len(),
            },
        );
    }
    stamps
}

fn build_report(
    root: &Path,
    files: &[ScannedFile],
    include_graph: &crate::discovery::IncludeGraph,
    stats: crate::discovery::DiscoveryStats,
    raw: Vec<Finding>,
    duration_ms: u64,
) -> ScanReport {
    let class_of: HashMap<String, crate::types::FileClass> =
        files.iter().map(|f| (f.rel_path.clone(), f.class)).collect();
    let findings = modifiers::apply(dedupe(raw, include_graph, &class_of));
    let sources: HashMap<String, String> = files
        .iter()
        .map(|f| (f.rel_path.clone(), f.text.clone()))
        .collect();
    ScanReport {
        root: root.display().to_string(),
        stats,
        findings,
        duration_ms,
        sources,
    }
}

/// Run the watch loop: initial full scan (cycle 0 event), then
/// poll → debounce → incremental re-scan cycles. `max_cycles`
/// bounds poll ticks for tests; `None` loops until killed.
pub fn run_watch(
    root: &Path,
    options: &ScanOptions,
    min_severity: Severity,
    poll_interval: Duration,
    max_cycles: Option<usize>,
    on_event: &dyn Fn(&WatchEvent),
) -> Result<(), String> {
    let started = Instant::now();
    let all = all_patterns();
    let patterns: Vec<_> = all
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

    // --- cycle 0: full discovery + scan -------------------------------------
    let disc = discover(root, options.follow_links)?;
    let mut cache: HashMap<String, Vec<Finding>> = HashMap::new();
    for file in &disc.files {
        let found = scan_one_file(file, &engine_a, &engine_b, options.include_comments);
        cache.insert(file.rel_path.clone(), found);
    }
    let raw: Vec<Finding> = disc
        .files
        .iter()
        .flat_map(|f| cache.get(&f.rel_path).cloned().unwrap_or_default())
        .collect();
    let mut report = build_report(
        root,
        &disc.files,
        &disc.include_graph,
        disc.stats.clone(),
        raw,
        started.elapsed().as_millis() as u64,
    );
    let mut progress = SessionProgress::new(&report.findings, min_severity);
    let mut snapshot = walk_stamps(root, options.follow_links);
    on_event(&WatchEvent {
        cycle: 0,
        report: report.clone(),
        delta: Delta::default(),
        progress,
    });

    // --- poll loop ------------------------------------------------------------
    let mut ticks = 0usize;
    loop {
        if let Some(max) = max_cycles {
            if ticks >= max {
                break;
            }
        }
        std::thread::sleep(poll_interval);
        ticks += 1;
        let walked = walk_stamps(root, options.follow_links);
        if diff_snapshots(&snapshot, &walked).is_empty() {
            continue;
        }
        // Debounce: let bursts of saves settle, then re-walk once.
        std::thread::sleep(poll_interval);
        let settled = walk_stamps(root, options.follow_links);
        let diff = diff_snapshots(&snapshot, &settled);
        snapshot = settled.clone();
        if diff.is_empty() {
            continue;
        }

        let cycle_start = Instant::now();
        let disc = discover(root, options.follow_links)?;
        let changed: HashSet<&str> = diff
            .changed
            .iter()
            .chain(diff.added.iter())
            .map(String::as_str)
            .collect();
        let live: HashSet<String> = disc.files.iter().map(|f| f.rel_path.clone()).collect();
        // Drop removed files from the cache.
        cache.retain(|rel, _| live.contains(rel));
        // Re-scan only changed/added files present in discovery.
        for file in &disc.files {
            if changed.contains(file.rel_path.as_str()) || !cache.contains_key(&file.rel_path) {
                let found =
                    scan_one_file(file, &engine_a, &engine_b, options.include_comments);
                cache.insert(file.rel_path.clone(), found);
            }
        }
        let raw: Vec<Finding> = disc
            .files
            .iter()
            .flat_map(|f| cache.get(&f.rel_path).cloned().unwrap_or_default())
            .collect();
        let new_report = build_report(
            root,
            &disc.files,
            &disc.include_graph,
            disc.stats.clone(),
            raw,
            cycle_start.elapsed().as_millis() as u64,
        );
        let delta = compute_delta(&report.findings, &new_report.findings);
        progress.refresh(&new_report.findings, min_severity);
        report = new_report;
        on_event(&WatchEvent {
            cycle: ticks,
            report: report.clone(),
            delta,
            progress,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Category, Confidence, Engine, GuardContext};
    use std::fs;
    use std::sync::{Arc, Mutex};

    fn finding(file: &str, id: &str, line: u32) -> Finding {
        Finding {
            pattern_id: id.into(),
            category: Category::Interrupt,
            severity: Severity::Breaking,
            confidence: Confidence::High,
            engine: Engine::B,
            file: file.into(),
            line,
            col: 1,
            matched_text: "InterruptAttach".into(),
            node_kind: Some("call_expression".into()),
            guard_context: GuardContext::None,
            co_located_patterns: Vec::new(),
            header_cascade_count: 0,
            review_required: false,
        }
    }

    #[test]
    fn delta_detects_resolved_and_introduced() {
        let prev = vec![finding("a.c", "MIGRATE-INT-001", 3), finding("a.c", "MIGRATE-INT-001", 3)];
        let next = vec![finding("a.c", "MIGRATE-INT-001", 3), finding("b.c", "MIGRATE-LOG-002", 1)];
        let d = compute_delta(&prev, &next);
        assert_eq!(d.resolved.len(), 1, "one duplicate resolved");
        assert_eq!(d.introduced.len(), 1);
        assert_eq!(d.introduced[0].file, "b.c");
        let same = compute_delta(&prev, &prev);
        assert!(same.resolved.is_empty() && same.introduced.is_empty());
    }

    #[test]
    fn snapshot_diff_classifies_changes() {
        let t = SystemTime::now();
        let s1 = FileStamp { modified: Some(t), len: 10 };
        let s2 = FileStamp { modified: Some(t), len: 99 };
        let old = HashMap::from([("a.c".to_string(), s1), ("b.c".to_string(), s1)]);
        let new = HashMap::from([("a.c".to_string(), s2), ("c.c".to_string(), s1)]);
        let d = diff_snapshots(&old, &new);
        assert_eq!(d.changed, vec!["a.c"]);
        assert_eq!(d.added, vec!["c.c"]);
        assert_eq!(d.removed, vec!["b.c"]);
        assert!(!d.is_empty());
        assert!(diff_snapshots(&old, &old).is_empty());
    }

    #[test]
    fn session_progress_fractions() {
        let fs_set = vec![
            finding("a.c", "MIGRATE-INT-001", 1),
            finding("a.c", "MIGRATE-INT-001", 2),
            finding("a.c", "MIGRATE-INT-001", 3),
            finding("a.c", "MIGRATE-INT-001", 4),
        ];
        let mut p = SessionProgress::new(&fs_set, Severity::Info);
        assert_eq!(p.breaking_start, 4);
        assert!((p.fraction(Severity::Breaking) - 0.0).abs() < 1e-9);
        p.refresh(&fs_set[..1], Severity::Info);
        assert!((p.fraction(Severity::Breaking) - 0.75).abs() < 1e-9);
        // Zero-start severity counts as fully resolved.
        assert!((p.fraction(Severity::Warning) - 1.0).abs() < 1e-9);
        // Severity floor excludes INFO-only progress from BREAKING.
        let p2 = SessionProgress::new(&fs_set, Severity::Warning);
        assert_eq!(p2.breaking_start, 4);
    }

    #[test]
    fn format_event_plain_and_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let report = crate::scan::scan(tmp.path(), &ScanOptions::default()).unwrap();
        let event = WatchEvent {
            cycle: 1,
            report,
            delta: Delta {
                resolved: vec![finding("a.c", "MIGRATE-INT-001", 1)],
                introduced: Vec::new(),
            },
            progress: SessionProgress {
                breaking_start: 4,
                breaking_now: 1,
                warning_start: 0,
                warning_now: 0,
                info_start: 0,
                info_now: 0,
            },
        };
        let plain = format_event(&event, true, false);
        assert!(plain.contains("Session progress:"), "{plain}");
        assert!(plain.contains("75% resolved"), "{plain}");
        assert!(plain.contains("Resolved: 1 · Introduced: 0"), "{plain}");
        assert!(!plain.contains('\x1b'));
        let inplace = format_event(&event, false, true);
        assert!(inplace.starts_with("\x1b[5A"), "{inplace:?}");
        assert!(inplace.contains("\x1b[K"));
    }

    #[test]
    fn watch_reports_resolved_finding_after_edit() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("main.c");
        fs::write(&file, "void f(void){ InterruptAttach(1, 0, 0, 0, 0); }\n").unwrap();
        let events: Arc<Mutex<Vec<WatchEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let root = tmp.path().to_path_buf();
        let handle = std::thread::spawn(move || {
            run_watch(
                &root,
                &ScanOptions::default(),
                Severity::Info,
                Duration::from_millis(25),
                Some(80),
                &|e| sink.lock().unwrap().push(e.clone()),
            )
            .expect("watch loop runs");
        });
        // Synchronize on the baseline event instead of a fixed
        // sleep: under full-suite parallel load the initial scan
        // can take longer than the sleep, and editing first makes
        // cycle 0 see the clean file (breaking_start reads 0) —
        // the long-standing flake in this test.
        let deadline = Instant::now() + Duration::from_secs(30);
        while events.lock().unwrap().is_empty() {
            assert!(
                Instant::now() < deadline,
                "watch baseline event never emitted within 30s"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::write(&file, "void f(void){}\n").unwrap();
        handle.join().expect("watch thread");
        let events = events.lock().unwrap();
        assert!(!events.is_empty(), "initial event emitted");
        assert_eq!(events[0].cycle, 0);
        assert_eq!(events[0].progress.breaking_start, 1);
        let resolved_something = events.iter().any(|e| {
            e.delta
                .resolved
                .iter()
                .any(|f| f.pattern_id == "MIGRATE-INT-001")
        });
        assert!(resolved_something, "edit must resolve INT-001: {events:?}");
        let last = events.last().unwrap();
        assert_eq!(last.progress.breaking_now, 0);
    }
}
