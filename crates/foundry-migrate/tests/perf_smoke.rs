//! §6.11 performance smoke test: a generated 100,000-line tree
//! (50 C files × 2,000 lines) with planted migration patterns
//! from several categories. Asserts the scan scales (planted
//! findings found) and completes within a generous debug bound
//! (30 s ≈ 6× the §6.11 spec target of 5 s, following the §5.16
//! precedent of loose in-test bounds). The strict spec targets
//! (100k lines < 5 s) are measured manually in release mode and
//! recorded in `docs/architecture/phase6-audit.md`.

use std::fs;
use std::time::Instant;

use foundry_migrate::scan::{scan, ScanOptions};

#[test]
fn scans_100k_line_tree_with_planted_patterns() {
    let tmp = tempfile::tempdir().unwrap();
    // Rotating planted findings, one every 100 lines per file.
    let plants: [&str; 5] = [
        "void plant_slogf(void){ slogf(1, \"x\"); }",
        "void plant_int(void){ InterruptAttach(1, 0, 0, 0, 0); }",
        "void plant_pci(void){ pci_attach(0, 0); }",
        "const char *plant_net = \"/net/node1/dev/ser1\";",
        "const char *plant_libc = \"libc.so.5\";",
    ];
    let mut planted = 0usize;
    for f in 0..50 {
        let mut content = String::with_capacity(2000 * 24);
        for line in 0..2000 {
            if line % 100 == 50 {
                content.push_str(plants[(f + line / 100) % plants.len()]);
                planted += 1;
            } else {
                content.push_str(&format!("static int v{f}_{line} = {line};\n"));
                continue;
            }
            content.push('\n');
        }
        fs::write(tmp.path().join(format!("src{f}.c")), content).unwrap();
    }
    assert_eq!(planted, 1000, "50 files × 20 plants");

    let started = Instant::now();
    let report = scan(tmp.path(), &ScanOptions::default()).expect("100k-line scan succeeds");
    let elapsed = started.elapsed();

    assert_eq!(report.stats.total_lines, 100_000);
    // Not every plant survives dedup necessarily (distinct lines,
    // so all should), but the DoD floor is ≥100 planted found.
    assert!(
        report.findings.len() >= 900,
        "expected ≥900 of 1000 planted findings, got {}",
        report.findings.len()
    );
    assert!(
        elapsed.as_secs() < 30,
        "100k-line scan took {elapsed:?}, bound is 30s (debug smoke bound)"
    );
}
