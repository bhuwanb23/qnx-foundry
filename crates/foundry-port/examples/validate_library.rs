//! Phase 16 real-world porter validation harness (offline).
//!
//! Runs build-system detection, the 37-rule matcher, and the patcher
//! against a real library tree *without* a QNX toolchain: diagnostics
//! are harvested from the actual sources using the same message shapes
//! `qcc`/`ld` would produce (the fixture method, at real-world scale),
//! matched in-process, and applied to a scratch copy for inspection.
//! Compilation on QNX remains an SDP-host step (see the validation
//! runbook); this harness covers detection + matching + patching.
//!
//! Usage:
//!   validate_library <repo> <out-report.json> <work-dir> [--strategy patch|shim]
//!
//! `<work-dir>` receives a patched copy of the tree plus a git diff.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use foundry_port::convergence::fingerprint;
use foundry_port::detect::detect_build_systems;
use foundry_port::diagnostics::{DiagSeverity, PortDiagnostic};
use foundry_port::patch::{ApplyContext, FixEngine, PureRustFixEngine};
use foundry_port::rules::{match_diagnostics_cached, MatchCache};
use foundry_port::FixStrategy;

const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const SKIP_DIRS: &[&str] = &[
    ".git", "build", "target", "out", "_build", "subprojects", "node_modules",
];

fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" | "inl" | "tcc")
    )
}

fn is_build_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "CMakeLists.txt"
        || name == "meson.build"
        || name == "meson_options.txt"
        || name == "Makefile"
        || name == "makefile"
        || name == "GNUmakefile"
        || name == "configure.ac"
        || name == "configure.in"
        || name.ends_with(".cmake")
        || name.ends_with(".am")
        || name.ends_with(".mk")
        || name.ends_with(".pc.in")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if SKIP_DIRS.contains(&name.as_str()) || name.starts_with("cmake-build-") {
                continue;
            }
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn diag(file: &str, line: u32, severity: DiagSeverity, message: String) -> PortDiagnostic {
    let id = fingerprint(file, line, &message);
    PortDiagnostic {
        file: file.to_string(),
        line,
        column: 0,
        severity,
        message,
        code: None,
        include_chain: Vec::new(),
        continuations: Vec::new(),
        symbol: None,
        instantiation_sites: Vec::new(),
        id,
    }
}

/// Count top-level commas in the argument list starting at `open`
/// (index of '('). Returns None when unbalanced on this line.
fn top_level_commas(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut commas = 0usize;
    for ch in text[open..].chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(commas);
                }
            }
            ',' if depth == 1 => commas += 1,
            _ => {}
        }
    }
    None
}

struct Harvest {
    diagnostics: Vec<PortDiagnostic>,
    socket_symbols: BTreeSet<String>,
    build_text: String,
}

fn harvest(repo: &Path) -> Harvest {
    let mut files = Vec::new();
    walk(repo, &mut files);
    files.sort();
    let mut seen: HashSet<(String, u32, String)> = HashSet::new();
    let mut diagnostics: Vec<PortDiagnostic> = Vec::new();
    let mut socket_symbols = BTreeSet::new();
    let mut build_text = String::new();

    let push = |d: PortDiagnostic,
                    diagnostics: &mut Vec<PortDiagnostic>,
                    seen: &mut HashSet<(String, u32, String)>| {
        if seen.insert((d.file.clone(), d.line, d.message.clone())) {
            diagnostics.push(d);
        }
    };

    for path in &files {
        let source = is_source(path);
        let build = is_build_file(path);
        if !source && !build {
            continue;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let rel = path
            .strip_prefix(repo)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if build {
            build_text.push_str(&text);
            build_text.push('\n');
        }
        for (idx, line) in text.lines().enumerate() {
            let lineno = (idx + 1) as u32;
            if build {
                for (flag, lib) in [
                    ("-lpthread", "pthread"),
                    ("-lrt", "rt"),
                    ("-ldl", "dl"),
                ] {
                    if line.contains(flag) {
                        push(
                            diag(
                                &rel,
                                lineno,
                                DiagSeverity::Error,
                                format!("library '{lib}' is unnecessary"),
                            ),
                            &mut diagnostics,
                            &mut seen,
                        );
                    }
                }
            }
            if !source {
                continue;
            }
            let trimmed = line.trim_start();
            // §16.1 harness accuracy: commented-out code is not a
            // diagnostic (spdlog/mosquitto comments mention headers
            // and symbols that must not be counted as live sites).
            if trimmed.starts_with("//") {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("#include") {
                let inc = rest.trim().trim_start_matches(['<', '"']);
                let inc = inc.split(['>', '"']).next().unwrap_or("");
                if !inc.is_empty() {
                    const KNOWN: &[&str] = &[
                        "sys/epoll.h",
                        "sys/eventfd.h",
                        "sys/timerfd.h",
                        "sys/signalfd.h",
                        "sys/prctl.h",
                        "sys/sendfile.h",
                        "sys/inotify.h",
                        "linux/futex.h",
                        "elf.h",
                        "malloc.h",
                        "features.h",
                        "execinfo.h",
                    ];
                    if KNOWN.contains(&inc) || inc.starts_with("linux/") {
                        push(
                            diag(
                                &rel,
                                lineno,
                                DiagSeverity::FatalError,
                                format!("{inc}: No such file or directory"),
                            ),
                            &mut diagnostics,
                            &mut seen,
                        );
                    }
                }
                continue;
            }
            // Call-site constructs (message shapes mirror the fixture).
            let undeclared =
                |sym: &str| format!("\u{2018}{sym}\u{2019} was not declared in this scope");
            let calls: &[(&str, &str, bool)] = &[
                ("memfd_create(", "memfd_create", false),
                ("getrandom(", "getrandom", false),
                ("sched_setaffinity(", "sched_setaffinity", false),
                ("accept4(", "accept4", false),
                ("pipe2(", "pipe2", false),
                ("getauxval(", "getauxval", false),
                ("sendfile(", "sendfile", false),
            ];
            for (needle, sym, _) in calls {
                if line.contains(needle) {
                    push(
                        diag(&rel, lineno, DiagSeverity::Error, undeclared(sym)),
                        &mut diagnostics,
                        &mut seen,
                    );
                }
            }
            for (tok, sym) in [
                ("SOCK_NONBLOCK", "SOCK_NONBLOCK"),
                ("SOCK_CLOEXEC", "SOCK_CLOEXEC"),
                ("MSG_NOSIGNAL", "MSG_NOSIGNAL"),
                ("CLOCK_MONOTONIC_RAW", "CLOCK_MONOTONIC_RAW"),
                ("O_TMPFILE", "O_TMPFILE"),
                ("TCP_FASTOPEN", "TCP_FASTOPEN"),
                ("TCP_INFO", "TCP_INFO"),
                ("SO_REUSEPORT", "SO_REUSEPORT"),
            ] {
                if line.contains(tok) {
                    push(
                        diag(&rel, lineno, DiagSeverity::Error, undeclared(sym)),
                        &mut diagnostics,
                        &mut seen,
                    );
                }
            }
            if line.contains("MADV_") && !line.trim_start().starts_with("//") {
                let mut rest = line;
                while let Some(pos) = rest.find("MADV_") {
                    let tail = &rest[pos + 5..];
                    let tok: String = tail
                        .chars()
                        .take_while(|c| c.is_ascii_uppercase() || *c == '_')
                        .collect();
                    if !tok.is_empty() && tok != "NORMAL" {
                        push(
                            diag(
                                &rel,
                                lineno,
                                DiagSeverity::Error,
                                undeclared(&format!("MADV_{tok}")),
                            ),
                            &mut diagnostics,
                            &mut seen,
                        );
                    }
                    rest = &rest[pos + 5..];
                }
            }
            if let Some(pos) = line.find("pthread_setname_np(") {
                if top_level_commas(line, pos + "pthread_setname_np".len()) == Some(2) {
                    push(
                        diag(
                            &rel,
                            lineno,
                            DiagSeverity::Error,
                            "too many arguments to function \u{2018}pthread_setname_np\u{2019}"
                                .to_string(),
                        ),
                        &mut diagnostics,
                        &mut seen,
                    );
                }
            }
            for sym in [
                "socket", "connect", "bind", "listen", "accept", "send", "recv", "sendto",
                "recvfrom", "getaddrinfo", "gethostbyname", "shutdown",
            ] {
                if line.contains(&format!("{sym}(")) {
                    socket_symbols.insert(sym.to_string());
                }
            }
            if line.contains("accept4(") {
                socket_symbols.insert("accept4".to_string());
            }
        }
    }
    diagnostics.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
    Harvest {
        diagnostics,
        socket_symbols,
        build_text,
    }
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let path = entry.path();
        let target = dst.join(&name);
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-C", &dir.to_string_lossy(), "-c", "user.email=validator@foundry.invalid", "-c", "user.name=foundry-validator"])
        .args(args)
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
        Err(_) => String::new(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: validate_library <repo> <out-report.json> <work-dir> [--strategy patch|shim]");
        std::process::exit(2);
    }
    let repo = PathBuf::from(&args[1]);
    let out_json = PathBuf::from(&args[2]);
    let work = PathBuf::from(&args[3]);
    let strategy = if args.iter().any(|a| a == "--strategy")
        && args.get(args.iter().position(|a| a == "--strategy").unwrap() + 1).is_some_and(|v| v == "shim")
    {
        FixStrategy::Shim
    } else {
        FixStrategy::Patch
    };

    let detection = detect_build_systems(&repo);
    let mut harvested = harvest(&repo);
    // Linker diagnostics (one per symbol), unless the build already
    // links libsocket explicitly.
    if !harvested.build_text.contains("-lsocket") && !harvested.build_text.contains("lsocket") {
        for sym in &harvested.socket_symbols {
            harvested.diagnostics.push(diag(
                "<linker>",
                0,
                DiagSeverity::Error,
                format!("undefined reference to `{sym}'"),
            ));
        }
    }
    let diagnostics = harvested.diagnostics;

    let mut cache = MatchCache::default();
    let plan = match_diagnostics_cached(&diagnostics, &repo, strategy, &mut cache);

    // Patch a scratch copy so the pristine tree is untouched.
    if work.exists() {
        let _ = std::fs::remove_dir_all(&work);
    }
    copy_tree(&repo, &work).expect("copy tree");
    let _ = git(&work, &["init", "-q"]);
    let _ = git(&work, &["add", "-A"]);
    let _ = git(&work, &["commit", "-qm", "pristine"]);
    let engine = PureRustFixEngine::new();
    let ctx = ApplyContext {
        strategy,
        toolchain_config: None,
        detection: detection.clone(),
    };
    let applied = engine.apply(&work, &plan, &ctx);
    let diff = git(&work, &["diff", "--no-ext-diff"]);

    let mut rule_histogram: BTreeMap<u32, usize> = BTreeMap::new();
    for item in &plan.items {
        *rule_histogram.entry(item.rule_id).or_insert(0) += 1;
    }
    let by_id: std::collections::HashMap<u64, &PortDiagnostic> =
        diagnostics.iter().map(|d| (d.id, d)).collect();
    let guarded: Vec<serde_json::Value> = plan
        .suppressed_by_guard
        .iter()
        .filter_map(|id| by_id.get(id))
        .map(|d| serde_json::json!({"file": d.file, "line": d.line, "message": d.message}))
        .collect();

    let report = serde_json::json!({
        "library_path": repo.to_string_lossy(),
        "strategy": format!("{strategy:?}"),
        "detection": {
            "system": format!("{:?}", detection.system()),
            "confidence": detection.primary.confidence,
            "entry_point": detection.primary.entry_point.to_string_lossy(),
            "alternatives": detection.alternatives.iter().map(|a| format!("{:?}({})", a.system, a.confidence)).collect::<Vec<_>>(),
            "header_only": detection.header_only,
            "main_header": detection.main_header,
            "nested_count": detection.nested.len(),
        },
        "diagnostics_harvested": diagnostics.len(),
        "socket_symbols": harvested.socket_symbols.iter().collect::<Vec<_>>(),
        "plan_items": plan.items.iter().map(|i| serde_json::json!({
            "rule_id": i.rule_id, "file": i.file, "line": i.line, "action": format!("{:?}", i.action),
        })).collect::<Vec<_>>(),
        "rule_histogram": rule_histogram.iter().map(|(k, v)| (k.to_string(), *v)).collect::<BTreeMap<_, _>>(),
        "unresolved": plan.unresolved.iter().map(|d| serde_json::json!({
            "file": d.file, "line": d.line, "message": d.message,
        })).collect::<Vec<_>>(),
        "suppressed_by_guard": guarded,
        "applied": applied.applied.iter().map(|a| serde_json::json!({
            "rule_id": a.rule_id, "file": a.file, "description": a.description,
        })).collect::<Vec<_>>(),
        "rejected": applied.rejected.iter().map(|r| serde_json::json!({
            "rule_id": r.rule_id, "file": r.file, "reason": r.reason,
        })).collect::<Vec<_>>(),
        "modified_files": applied.modified_files.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
        "diff_bytes": diff.len(),
    });
    let text = serde_json::to_string_pretty(&report).expect("serialize report");
    std::fs::write(&out_json, text).expect("write report");
    std::fs::write(work.join("..").join("last-diff.patch"), &diff).ok();
    if let Some(patch_path) = out_json.parent().map(|p| p.join("last-diff.patch")) {
        let _ = std::fs::write(&patch_path, &diff);
    }

    println!("detection: {:?} ({}%) header_only={}", detection.system(), detection.primary.confidence, detection.header_only);
    println!("diagnostics harvested: {}", diagnostics.len());
    println!("plan items: {} (rules: {:?})", plan.items.len(), rule_histogram);
    println!("unresolved: {}", plan.unresolved.len());
    println!("suppressed_by_guard: {}", plan.suppressed_by_guard.len());
    println!("applied: {} rejected: {} modified_files: {}", applied.applied.len(), applied.rejected.len(), applied.modified_files.len());
    println!("report: {} (diff {} bytes)", out_json.display(), diff.len());
}
