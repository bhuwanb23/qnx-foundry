//! §7.5 performance smokes (generated inputs, generous debug
//! bounds — strict spec targets are <100 ms buildfile / <5 s
//! for 10 MB logs in release; recorded actuals live in the
//! Phase 7 audit).

use std::fs;
use std::time::Instant;

#[test]
fn buildfile_perf_smoke() {
    let tmp = tempfile::tempdir().unwrap();
    // 10 included files + main ≈ 500 lines total.
    for i in 0..10 {
        let mut body = String::from("[image]\n");
        for j in 0..44 {
            body.push_str(&format!(
                "${{QNX_TARGET}}/usr/lib/libmod{i}_{j}.so [perms=0644]\n"
            ));
        }
        fs::write(tmp.path().join(format!("inc{i}.buildfile")), body).unwrap();
    }
    let mut main = String::from("[image]\n${QNX_TARGET}/usr/bin/io-sock [perms=0755 abilities=io_net,net_config,net_control]\n");
    for i in 0..10 {
        main.push_str(&format!("%include \"inc{i}.buildfile\"\n"));
    }
    main.push_str("[+script]\nslogger2 -b 64k\nio-sock\n");
    let path = tmp.path().join("main.buildfile");
    fs::write(&path, &main).unwrap();

    let db = foundry_analyze::capabilities::CapabilitiesDb::builtin();
    let start = Instant::now();
    let outcome = foundry_analyze::parser::parse_buildfile(&path).unwrap();
    let mut ctx = foundry_analyze::rules::RuleContext::new(
        foundry_analyze::rules::ServicesProfile::Standard,
        path.display().to_string(),
    );
    ctx.qnx_target = None;
    let findings = foundry_analyze::engine::run_rules(&outcome.root, &db, &ctx);
    let elapsed = start.elapsed();
    eprintln!(
        "buildfile perf: 500-line/10-include parse+lint in {:?} ({} findings)",
        elapsed,
        findings.len()
    );
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(outcome.root.image_entries().len(), 441);
    assert!(
        elapsed.as_secs() < 5,
        "debug bound 5s (release target <100ms); took {elapsed:?}"
    );
}

#[test]
fn logs_perf_smoke() {
    // ~200k entries (~10 MB): the §7.5 DoD scale.
    let mut text = String::with_capacity(10_500_000);
    let sevs = ["I", "I", "I", "I", "I", "I", "W", "I", "E", "I"];
    for i in 0..200_000u64 {
        let sev = sevs[(i % 10) as usize];
        text.push_str(&format!(
            "{} comp{}:1 {} periodic message number {}\n",
            i * 10,
            i % 20,
            sev,
            i
        ));
    }
    let start = Instant::now();
    let session = foundry_analyze::slog2::parse_slog2_text(&text, "perf.log", None);
    let analysis = foundry_analyze::loganalysis::analyze(
        &session,
        &foundry_analyze::loganalysis::AnalysisOptions::default(),
    );
    let elapsed = start.elapsed();
    eprintln!(
        "logs perf: {} entries parse+analyze in {:?} ({} bursts)",
        session.entries.len(),
        elapsed,
        analysis.bursts.len()
    );
    assert_eq!(session.entries.len(), 200_000);
    assert!(
        elapsed.as_secs() < 30,
        "debug bound 30s (release target <5s); took {elapsed:?}"
    );
}
