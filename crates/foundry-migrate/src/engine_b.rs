//! §6.2 Engine B — AST scanner (pure-Rust AST-lite implementation).
//!
//! The spec calls for tree-sitter with `tree-sitter-c/-cpp`
//! grammars. That requires a host C compiler, which this
//! workspace deliberately avoids (see the dependency policy in
//! the root `Cargo.toml`; the same constraint already produced
//! the Phase 5 pure-Rust patcher deviation). Engine B therefore
//! ships as a tokenizer-based syntactic analyzer behind the
//! [`AstEngine`] trait: it emits the same node-kind labels
//! (`call_expression`, `preproc_include`, `identifier`, …),
//! precise locations, and the preprocessor guard map the spec
//! requires, while immunity to comments/strings and exact-name
//! (non-substring) call matching match tree-sitter's guarantees
//! for the pattern shapes in §6.3. A tree-sitter implementation
//! can replace [`PureRustAstEngine`] behind this trait later.
//!
//! Documented approximations: no full expression grammar
//! (argument analysis is token-window based), macro bodies in
//! `#define` lines are not tokenized, and INT-002's
//! `initializer_pair` label is assigned by co-location rather
//! than true initializer parsing.

use std::collections::HashSet;

use crate::discovery::ScannedFile;
use crate::engine_a::line_col;
use crate::regions::RegionMap;
use crate::types::{
    AstQuery, Engine, EngineKind, Finding, GuardContext, Pattern,
};

/// Engine B seam (§6.2). Implementations must be usable from
/// multiple scan threads (the orchestrator parallels per file).
pub trait AstEngine: Send + Sync {
    fn scan(&self, file: &ScannedFile, regions: &RegionMap) -> Vec<Finding>;
}

/// Pure-Rust AST-lite Engine B. Construct once per scan.
pub struct PureRustAstEngine {
    patterns: Vec<Pattern>,
}

impl PureRustAstEngine {
    pub fn new(patterns: &[Pattern]) -> PureRustAstEngine {
        PureRustAstEngine {
            patterns: patterns
                .iter()
                .filter(|p| {
                    p.ast_query.is_some()
                        && matches!(p.engine, EngineKind::B | EngineKind::AB)
                })
                .cloned()
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokKind {
    Ident,
    Number,
    StrLit,
    Other,
}

#[derive(Debug, Clone)]
struct Tok {
    kind: TokKind,
    start: usize,
    end: usize,
}

struct IncludeHit {
    path: String,
    angled: bool,
    byte_off: usize,
}

impl AstEngine for PureRustAstEngine {
    fn scan(&self, file: &ScannedFile, regions: &RegionMap) -> Vec<Finding> {
        if !file.class.ast_eligible() {
            return Vec::new();
        }
        let guards = guard_contexts(file);
        let toks = tokenize(file, regions);
        let includes = include_directives(file);
        let text = &file.text;
        // Pattern pre-filter (spec 16.5.3): the set of identifier
        // spellings present in this file. A pattern whose required
        // literal cannot occur is skipped without its token scan —
        // clean files cost O(tokens) once, not O(patterns x tokens).
        // The filter is an exact superset of each arm's match
        // condition, so it can never skip a true positive.
        let idents: HashSet<&str> = toks
            .iter()
            .filter(|t| t.kind == TokKind::Ident)
            .map(|t| tok_text(file, t))
            .collect();

        // File-level facts for co-location/absence-gated patterns.
        let has_interrupt_attach = toks
            .iter()
            .any(|t| t.kind == TokKind::Ident && tok_text(file, t) == "InterruptAttach" && is_call_at(&toks, file, t));
        let has_sigev_def = toks
            .iter()
            .any(|t| t.kind == TokKind::Ident && tok_text(file, t) == "POSIX_SPAWN_SETSIGDEF");
        let has_cycles_scaling = text.contains("cycles_per_sec");

        let mut out = Vec::new();
        for pat in &self.patterns {
            let query = pat.ast_query.expect("filtered in new()");
            if !query_plausible(&query, &idents, &includes, text) {
                continue;
            }
            let emit = |byte_off: usize,
                            matched_text: String,
                            node_kind: &str,
                            out: &mut Vec<Finding>| {
                let (line1, _) = line_col(file, byte_off);
                out.push(Finding {
                    pattern_id: pat.id.to_string(),
                    category: pat.category,
                    severity: pat.severity,
                    confidence: pat.base_confidence,
                    engine: Engine::B,
                    file: file.rel_path.clone(),
                    line: line1,
                    col: line_col(file, byte_off).1,
                    matched_text,
                    node_kind: Some(node_kind.to_string()),
                    guard_context: guards
                        .get((line1 - 1) as usize)
                        .copied()
                        .unwrap_or(GuardContext::None),
                    co_located_patterns: Vec::new(),
                    header_cascade_count: 0,
                    review_required: false,
                });
            };
            match query {
                AstQuery::CallExact(name) => {
                    if pat.id == "MIGRATE-INT-003" && !has_interrupt_attach {
                        continue;
                    }
                    for t in call_sites(&toks, file, name) {
                        emit(t.start, name.to_string(), "call_expression", &mut out);
                    }
                }
                AstQuery::CallAnyOf(names) => {
                    for t in &toks {
                        if t.kind != TokKind::Ident {
                            continue;
                        }
                        let txt = tok_text(file, t);
                        if names.contains(&txt) && is_call_at(&toks, file, t) {
                            emit(t.start, txt.to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::CallPrefix(prefix) => {
                    for t in &toks {
                        if t.kind != TokKind::Ident {
                            continue;
                        }
                        let txt = tok_text(file, t);
                        if txt.starts_with(prefix) && is_call_at(&toks, file, t) {
                            emit(t.start, txt.to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::CallPrefixAnyOf(prefixes) => {
                    for t in &toks {
                        if t.kind != TokKind::Ident {
                            continue;
                        }
                        let txt = tok_text(file, t);
                        if prefixes.iter().any(|p| txt.starts_with(p))
                            && is_call_at(&toks, file, t)
                        {
                            emit(t.start, txt.to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::CallArgToken(call, arg) => {
                    for t in call_sites(&toks, file, call) {
                        if args_contain_ident(&toks, file, t, arg) {
                            emit(t.start, call.to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::MmapLegacyFlags => {
                    for t in call_sites(&toks, file, "mmap") {
                        if args_contain_ident(&toks, file, t, "MAP_NOSYNC")
                            || args_contain_ident(&toks, file, t, "MAP_LAZY")
                        {
                            emit(t.start, "mmap".to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::DlopenVersionedLibc => {
                    for t in call_sites(&toks, file, "dlopen") {
                        if let Some(s) = first_string_arg(&toks, file, t) {
                            if is_versioned_libc(&s) {
                                emit(t.start, s, "call_expression", &mut out);
                            }
                        }
                    }
                }
                AstQuery::ThreadCtlRunmaskLiteral => {
                    for t in call_sites(&toks, file, "ThreadCtl") {
                        if args_contain_ident(&toks, file, t, "_NTO_TCTL_RUNMASK")
                            && args_small_int_literal(&toks, file, t)
                        {
                            emit(t.start, "ThreadCtl".to_string(), "call_expression", &mut out);
                        }
                    }
                }
                AstQuery::SysconfOnlnEqualsOne => {
                    for (off, matched) in sysconf_eq_one(&toks, file) {
                        emit(off, matched, "binary_expression", &mut out);
                    }
                }
                AstQuery::LibcMinorCompare => {
                    for (off, matched) in libc_minor_compares(file) {
                        emit(off, matched, "preproc_if", &mut out);
                    }
                }
                AstQuery::IncludeContains(marker) => {
                    for inc in &includes {
                        if inc.path.contains(marker) {
                            emit(
                                inc.byte_off,
                                include_matched_text(inc),
                                "preproc_include",
                                &mut out,
                            );
                        }
                    }
                }
                AstQuery::IncludeAnyOf(markers) => {
                    for inc in &includes {
                        if markers.iter().any(|m| inc.path.contains(m)) {
                            emit(
                                inc.byte_off,
                                include_matched_text(inc),
                                "preproc_include",
                                &mut out,
                            );
                        }
                    }
                }
                AstQuery::Identifier(name) => {
                    // INT-002/INT-004 share the SIGEV_INTR query;
                    // INT-001 co-location decides which pattern fires.
                    let gated = match pat.id {
                        "MIGRATE-INT-002" => has_interrupt_attach,
                        "MIGRATE-INT-004" => !has_interrupt_attach,
                        "MIGRATE-PROC-004" => !has_sigev_def,
                        _ => true,
                    };
                    if !gated {
                        continue;
                    }
                    let node_kind = if pat.id == "MIGRATE-INT-002" {
                        "initializer_pair"
                    } else {
                        "identifier"
                    };
                    for t in &toks {
                        if t.kind == TokKind::Ident && tok_text(file, t) == name {
                            emit(t.start, name.to_string(), node_kind, &mut out);
                        }
                    }
                }
                AstQuery::IdentifierAnyOf(names) => {
                    for t in &toks {
                        if t.kind != TokKind::Ident {
                            continue;
                        }
                        let txt = tok_text(file, t);
                        if names.contains(&txt) {
                            emit(t.start, txt.to_string(), "identifier", &mut out);
                        }
                    }
                }
                AstQuery::IdentifierPrefix(prefix) => {
                    for t in &toks {
                        if t.kind != TokKind::Ident {
                            continue;
                        }
                        let txt = tok_text(file, t);
                        if txt.starts_with(prefix) {
                            emit(t.start, txt.to_string(), "identifier", &mut out);
                        }
                    }
                }
                AstQuery::Macro(name) => {
                    for (idx, t) in toks.iter().enumerate() {
                        if t.kind != TokKind::Ident || tok_text(file, t) != name {
                            continue;
                        }
                        let node_kind = if next_nonspace_is_paren(&toks, file, idx) {
                            "macro_invocation"
                        } else {
                            "identifier"
                        };
                        emit(t.start, name.to_string(), node_kind, &mut out);
                    }
                }
            }
            // MISC-002 (ClockCycles) is absence-gated on syspage
            // scaling anywhere in the translation unit.
            if pat.id == "MIGRATE-MISC-002" && has_cycles_scaling {
                out.retain(|f| f.pattern_id != "MIGRATE-MISC-002");
            }
        }
        out
    }
}

/// Whether `query` could possibly match this file, given the
/// identifier spellings present (`idents`), the include targets,
/// and the raw text — the §16.5.3 pattern pre-filter. Every arm
/// mirrors the necessary condition of its scan loop below, so a
/// `false` here guarantees the loop would emit nothing.
fn query_plausible(
    query: &AstQuery,
    idents: &HashSet<&str>,
    includes: &[IncludeHit],
    text: &str,
) -> bool {
    match *query {
        AstQuery::CallExact(name) | AstQuery::Identifier(name) | AstQuery::Macro(name) => {
            idents.contains(name)
        }
        AstQuery::CallArgToken(call, _) => idents.contains(call),
        AstQuery::CallAnyOf(names) | AstQuery::IdentifierAnyOf(names) => {
            names.iter().any(|n| idents.contains(*n))
        }
        AstQuery::CallPrefix(prefix) | AstQuery::IdentifierPrefix(prefix) => {
            idents.iter().any(|i| i.starts_with(prefix))
        }
        AstQuery::CallPrefixAnyOf(prefixes) => prefixes
            .iter()
            .any(|p| idents.iter().any(|i| i.starts_with(*p))),
        AstQuery::MmapLegacyFlags => idents.contains("mmap"),
        AstQuery::DlopenVersionedLibc => idents.contains("dlopen"),
        AstQuery::ThreadCtlRunmaskLiteral => idents.contains("ThreadCtl"),
        AstQuery::SysconfOnlnEqualsOne => idents.contains("sysconf"),
        AstQuery::LibcMinorCompare => text.contains("__LIBC_MINOR__"),
        AstQuery::IncludeContains(marker) => {
            includes.iter().any(|i| i.path.contains(marker))
        }
        AstQuery::IncludeAnyOf(markers) => markers
            .iter()
            .any(|m| includes.iter().any(|i| i.path.contains(*m))),
    }
}

fn include_matched_text(inc: &IncludeHit) -> String {
    if inc.angled {
        format!("#include <{}>", inc.path)
    } else {
        format!("#include \"{}\"", inc.path)
    }
}

fn tok_text<'a>(file: &'a ScannedFile, tok: &Tok) -> &'a str {
    &file.text[tok.start..tok.end.min(file.text.len())]
}

/// Tokenizes code regions only. Directive lines (`#...`) produce
/// no tokens (handled by the directive scans); comments produce
/// none (immunity by construction); string/char literals become
/// single `StrLit` tokens.
fn tokenize(file: &ScannedFile, regions: &RegionMap) -> Vec<Tok> {
    let bytes = file.text.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0usize;
    let mut at_line_start = true;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            at_line_start = true;
            i += 1;
            continue;
        }
        if at_line_start && (b == b'#' || b == b' ' || b == b'\t' || b == b'\r') {
            // Possible directive line: confirm before skipping.
            if b == b'#' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                    i += 1;
                }
                continue;
            }
            i += 1;
            continue;
        }
        at_line_start = false;
        match regions.region_at(i) {
            crate::regions::Region::Code => {
                if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
                    let start = i;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
                    {
                        i += 1;
                    }
                    toks.push(Tok { kind: TokKind::Ident, start, end: i });
                } else if b.is_ascii_digit() {
                    let start = i;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_' | b'\''))
                    {
                        i += 1;
                    }
                    toks.push(Tok { kind: TokKind::Number, start, end: i });
                } else if b == b'"' {
                    let start = i;
                    i += 1;
                    while i < bytes.len() && regions.region_at(i) == crate::regions::Region::StrLit && bytes[i] != b'"' {
                        if bytes[i] == b'\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1; // closing quote
                    }
                    toks.push(Tok { kind: TokKind::StrLit, start, end: i });
                } else if b == b'\'' {
                    // Character literal: consume through region run.
                    let start = i;
                    while i < bytes.len()
                        && regions.region_at(i) == crate::regions::Region::CharLit
                    {
                        i += 1;
                    }
                    toks.push(Tok { kind: TokKind::Other, start, end: i });
                } else if b.is_ascii_whitespace() {
                    i += 1;
                } else {
                    toks.push(Tok { kind: TokKind::Other, start: i, end: i + 1 });
                    i += 1;
                }
            }
            crate::regions::Region::StrLit => {
                // String token starting mid-run (e.g. after a
                // prefix like L"..."): consume the whole literal.
                let start = i;
                while i < bytes.len() && regions.region_at(i) == crate::regions::Region::StrLit {
                    i += 1;
                }
                toks.push(Tok { kind: TokKind::StrLit, start, end: i });
            }
            _ => {
                // Comments and char-literal interiors: no tokens.
                i += 1;
            }
        }
    }
    toks
}

fn is_call_at(toks: &[Tok], file: &ScannedFile, tok: &Tok) -> bool {
    let pos = toks.iter().position(|t| t.start == tok.start);
    match pos {
        Some(idx) => {
            if !next_nonspace_is_paren(toks, file, idx) {
                return false;
            }
            // AST-lite declaration filter: `int foo(` / `void foo(`
            // (identifier directly after a type/name token) is a
            // declaration or definition, not a call. Control-flow
            // keywords (`return foo(`, `if (foo(`) still count.
            match idx.checked_sub(1).and_then(|i| toks.get(i)) {
                Some(prev) if prev.kind == TokKind::Ident => {
                    const KEYWORDS: [&str; 8] = [
                        "return", "if", "while", "for", "switch", "sizeof", "case", "else",
                    ];
                    KEYWORDS.contains(&tok_text(file, prev))
                }
                Some(prev) if prev.kind == TokKind::Number || prev.kind == TokKind::StrLit => {
                    false
                }
                _ => true,
            }
        }
        None => false,
    }
}

fn next_nonspace_is_paren(toks: &[Tok], file: &ScannedFile, idx: usize) -> bool {
    toks.get(idx + 1)
        .is_some_and(|t| t.kind == TokKind::Other && tok_text(file, t) == "(")
}

fn call_sites<'a>(toks: &'a [Tok], file: &ScannedFile, name: &str) -> Vec<&'a Tok> {
    toks.iter()
        .filter(|t| t.kind == TokKind::Ident && tok_text(file, t) == name && is_call_at(toks, file, t))
        .collect()
}

/// Tokens between the call's `(` (at `call_tok`+1) and its matching `)`.
fn call_arg_tokens<'a>(toks: &'a [Tok], file: &ScannedFile, call_tok: &Tok) -> Vec<&'a Tok> {
    let Some(pos) = toks.iter().position(|t| t.start == call_tok.start) else {
        return Vec::new();
    };
    let mut depth = 0i32;
    let mut started = false;
    let mut out = Vec::new();
    for t in &toks[pos + 1..] {
        let txt = tok_text(file, t);
        if t.kind == TokKind::Other && txt == "(" {
            depth += 1;
            started = true;
            continue;
        }
        if t.kind == TokKind::Other && txt == ")" {
            depth -= 1;
            if started && depth == 0 {
                break;
            }
            continue;
        }
        if started {
            out.push(t);
        }
    }
    out
}

fn args_contain_ident(toks: &[Tok], file: &ScannedFile, call_tok: &Tok, name: &str) -> bool {
    call_arg_tokens(toks, file, call_tok)
        .iter()
        .any(|t| t.kind == TokKind::Ident && tok_text(file, t) == name)
}

fn args_small_int_literal(toks: &[Tok], file: &ScannedFile, call_tok: &Tok) -> bool {
    call_arg_tokens(toks, file, call_tok).iter().any(|t| {
        if t.kind != TokKind::Number {
            return false;
        }
        parse_int_literal(tok_text(file, t)).is_some_and(|v| (1..16).contains(&v))
    })
}

fn first_string_arg(toks: &[Tok], file: &ScannedFile, call_tok: &Tok) -> Option<String> {
    let args = call_arg_tokens(toks, file, call_tok);
    let s = args.iter().find(|t| t.kind == TokKind::StrLit)?;
    let raw = tok_text(file, s);
    // Strip surrounding quotes (and a possible L/u8 prefix run).
    let inner = raw
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(raw);
    Some(inner.to_string())
}

fn is_versioned_libc(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("libc.so.") else {
        return false;
    };
    rest.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn parse_int_literal(text: &str) -> Option<i64> {
    let t = text.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

/// `sysconf(_SC_NPROCESSORS_ONLN) == 1` (either operand order).
/// Returns (byte_offset, matched_text) hits.
fn sysconf_eq_one(toks: &[Tok], file: &ScannedFile) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for w in toks.windows(7) {
        let t: Vec<&str> = w.iter().map(|x| tok_text(file, x)).collect();
        let forward = t[..6] == ["sysconf", "(", "_SC_NPROCESSORS_ONLN", ")", "=", "="]
            && w[6].kind == TokKind::Number
            && t[6] == "1";
        let reversed = t[0] == "1"
            && w[0].kind == TokKind::Number
            && t[1..] == ["=", "=", "sysconf", "(", "_SC_NPROCESSORS_ONLN", ")"];
        if forward || reversed {
            let span_start = w[0].start;
            let span_end = w[6].end;
            out.push((span_start, file.text[span_start..span_end].trim().to_string()));
        }
    }
    out
}

/// Preprocessor conditional scan for LIBC-003.
fn libc_minor_compares(file: &ScannedFile) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (line_idx, line) in file.lines().enumerate() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('#') else {
            continue;
        };
        let rest = rest.trim_start();
        let directive = rest.split_whitespace().next().unwrap_or("");
        if directive != "if" && directive != "elif" {
            continue;
        }
        if !rest.contains("__LIBC_MINOR__") {
            continue;
        }
        // Any integer literal ≤ 5 in the condition (approximation
        // of the comparison value — documented AST-lite trade-off).
        let mut has_small = false;
        let mut num = String::new();
        let flush = |num: &mut String, has_small: &mut bool| {
            if !num.is_empty() {
                if let Ok(v) = num.parse::<i64>() {
                    if (0..=5).contains(&v) {
                        *has_small = true;
                    }
                }
                num.clear();
            }
        };
        for ch in rest.chars() {
            if ch.is_ascii_digit() {
                num.push(ch);
            } else {
                flush(&mut num, &mut has_small);
            }
        }
        flush(&mut num, &mut has_small);
        if has_small {
            let byte_off = file.line_starts[line_idx] as usize
                + (line.len() - line.trim_start().len());
            out.push((byte_off, line.trim().to_string()));
        }
    }
    out
}

/// `#include` directives with paths (directive lines only).
fn include_directives(file: &ScannedFile) -> Vec<IncludeHit> {
    let mut out = Vec::new();
    for (line_idx, line) in file.lines().enumerate() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('#') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(after) = rest.strip_prefix("include") else {
            continue;
        };
        let after = after.trim_start();
        let (path, angled) = if let Some(stripped) = after.strip_prefix('<') {
            match stripped.find('>') {
                Some(end) => (stripped[..end].to_string(), true),
                None => continue,
            }
        } else if let Some(stripped) = after.strip_prefix('"') {
            match stripped.find('"') {
                Some(end) => (stripped[..end].to_string(), false),
                None => continue,
            }
        } else {
            continue;
        };
        let lead = line.len() - trimmed.len();
        out.push(IncludeHit {
            path,
            angled,
            byte_off: file.line_starts[line_idx] as usize + lead,
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CondKind {
    QnxPos,
    QnxNeg,
    LinuxPos,
    Zero,
    Version,
    Other,
}

struct Frame {
    current: GuardContext,
    neg: GuardContext,
}

fn classify_condition(cond: &str) -> CondKind {
    let c: String = cond.chars().filter(|ch| !ch.is_whitespace()).collect();
    if c == "0" {
        return CondKind::Zero;
    }
    if c.contains("__QNX_MAJOR__") || c.contains("__QNX_MINOR__") {
        return CondKind::Version;
    }
    let is_qnx = c.contains("__QNX__");
    let is_linux = c.contains("__linux__");
    match (is_qnx, is_linux) {
        (true, _) => CondKind::QnxPos,
        (false, true) => CondKind::LinuxPos,
        _ => CondKind::Other,
    }
}

fn frame_for(kind: CondKind, inverted: bool) -> Frame {
    // `inverted` = #ifndef form: true-branch is the neg context.
    let (pos, neg) = match kind {
        CondKind::QnxPos => (GuardContext::IfdefQnx, GuardContext::IfndefQnx),
        CondKind::LinuxPos => (GuardContext::IfLinux, GuardContext::None),
        CondKind::Zero => (GuardContext::IfZero, GuardContext::None),
        CondKind::Version => (GuardContext::VersionConditional, GuardContext::None),
        CondKind::Other => (GuardContext::None, GuardContext::None),
        CondKind::QnxNeg => (GuardContext::IfndefQnx, GuardContext::IfdefQnx),
    };
    if inverted {
        Frame { current: neg, neg: pos }
    } else {
        Frame { current: pos, neg }
    }
}

/// Per-line guard contexts (§6.2 preprocessor guard map).
/// `#if 0` anywhere in the stack wins (dead code is dead);
/// otherwise the innermost non-None frame context applies.
pub fn guard_contexts(file: &ScannedFile) -> Vec<GuardContext> {
    let mut out: Vec<GuardContext> = Vec::with_capacity(file.line_count());
    let mut stack: Vec<Frame> = Vec::new();
    for line in file.lines() {
        let trimmed = line.trim_start();
        let directive = trimmed
            .strip_prefix('#')
            .map(|r| r.trim_start())
            .map(|r| r.split_whitespace().next().unwrap_or(""))
            .unwrap_or("");
        let cond_src = trimmed
            .strip_prefix('#')
            .map(|r| r.trim_start())
            .and_then(|r| r.split_once(char::is_whitespace).map(|(_, after)| after.trim()))
            .unwrap_or("");
        match directive {
            "ifdef" | "ifndef" => {
                // Context of the directive line itself = outer.
                out.push(current_context(&stack));
                let inverted = directive == "ifndef";
                let kind = classify_condition(cond_src);
                let kind = if inverted && kind == CondKind::QnxPos {
                    CondKind::QnxNeg
                } else {
                    kind
                };
                stack.push(frame_for(kind, false));
            }
            "if" => {
                out.push(current_context(&stack));
                let kind = classify_condition(cond_src);
                stack.push(frame_for(kind, false));
            }
            "elif" => {
                out.push(current_context(&stack));
                if let Some(top) = stack.last_mut() {
                    let kind = classify_condition(cond_src);
                    let f = frame_for(kind, false);
                    top.current = f.current;
                    top.neg = f.neg;
                }
            }
            "else" => {
                out.push(current_context(&stack));
                if let Some(top) = stack.last_mut() {
                    top.current = top.neg;
                }
            }
            "endif" => {
                out.push(current_context(&stack));
                stack.pop();
            }
            _ => {
                out.push(current_context(&stack));
            }
        }
    }
    out
}

fn current_context(stack: &[Frame]) -> GuardContext {
    if stack.iter().any(|f| f.current == GuardContext::IfZero) {
        return GuardContext::IfZero;
    }
    stack
        .iter()
        .rev()
        .map(|f| f.current)
        .find(|c| *c != GuardContext::None)
        .unwrap_or(GuardContext::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::all_patterns;
    use crate::regions::RegionMap;
    use crate::types::FileClass;

    fn scan_src(text: &str) -> Vec<Finding> {
        scan_as(text, FileClass::Source)
    }

    fn scan_as(text: &str, class: FileClass) -> Vec<Finding> {
        let mut starts = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push((i + 1) as u32);
            }
        }
        if starts.len() > 1 && *starts.last().unwrap() as usize == text.len() {
            starts.pop();
        }
        let file = ScannedFile {
            rel_path: "src/x.c".into(),
            abs_path: "src/x.c".into(),
            class,
            text: text.into(),
            line_starts: starts,
        };
        let regions = RegionMap::classify(&file.text);
        PureRustAstEngine::new(&all_patterns()).scan(&file, &regions)
    }

    fn find<'a>(f: &'a [Finding], id: &str) -> Vec<&'a Finding> {
        f.iter().filter(|x| x.pattern_id == id).collect()
    }

    #[test]
    fn call_exact_ignores_comments_strings_and_longer_names() {
        let text = "\
int InterruptAttach(int v);\n\
// InterruptAttach( in a comment\n\
char *s = \"InterruptAttach(\";\n\
int InterruptAttachCallback(void);\n\
void f(void) { InterruptAttach(1, h, 0, 0, 0); }\n";
        let findings = scan_src(text);
        let hits = find(&findings, "MIGRATE-INT-001");
        assert_eq!(hits.len(), 1, "only the real call (line 2 is a decl — no paren-call? decl has paren too): {findings:?}");
    }

    #[test]
    fn interrupt_old_model_family() {
        let text = "\
#include <sys/slog.h>\n\
void f(void) {\n\
  InterruptAttach(7, handler, 0, 0, 0);\n\
  SIGEV_INTR(&ev);\n\
  InterruptWait();\n\
}\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-INT-001").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-INT-002").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-INT-003").len(), 1);
        assert!(find(&findings, "MIGRATE-INT-004").is_empty());
        let log_inc = find(&findings, "MIGRATE-LOG-001");
        assert_eq!(log_inc.len(), 1);
        assert_eq!(log_inc[0].node_kind.as_deref(), Some("preproc_include"));
        assert_eq!(log_inc[0].matched_text, "#include <sys/slog.h>");
    }

    #[test]
    fn sigev_intr_alone_is_int_004() {
        let text = "void f(void) { SIGEV_INTR(&ev); }\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-INT-004").len(), 1);
        assert!(find(&findings, "MIGRATE-INT-002").is_empty());
    }

    #[test]
    fn logging_family() {
        let text = "\
#include <sys/slog.h>\n\
#include <sys/slog2.h>\n\
int g = SLOG_DEBUG;\n\
int h = SLOG2_DEBUG;\n\
void f(void) { slogf(1, \"x\"); syslog(6, \"y\"); _SLOG_SETCODE(1, 2); }\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-LOG-001").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-LOG-002").len(), 1, "{findings:?}");
        assert_eq!(find(&findings, "MIGRATE-LOG-003").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-LOG-004").len(), 1, "SLOG2_ must not match: {findings:?}");
        assert_eq!(find(&findings, "MIGRATE-LOG-007").len(), 1);
    }

    #[test]
    fn pci_prefix_family() {
        let text = "\
#include <hw/pci.h>\n\
void f(void) { pci_attach(1); pci_attach_device(1); pci_read_config32(0); pci_write_config8(0); }\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-DRV-001").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-DRV-002").len(), 1, "{findings:?}");
        assert_eq!(find(&findings, "MIGRATE-DRV-003").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-DRV-004").len(), 2, "{findings:?}");
    }

    #[test]
    fn dlopen_and_flag_arg_queries() {
        let text = "\
void *h = dlopen(\"libc.so.5\", 1);\n\
void *g = dlopen(NULL, 1);\n\
void *m = mmap(0, 9, 3, MAP_SHARED | MAP_NOSYNC, -1, 0);\n\
int c = ChannelCreate(_NTO_CHF_FIXED_PRIORITY);\n\
int t = ThreadCtl(_NTO_TCTL_IO_PRIV, 0);\n\
int r = ThreadCtl(_NTO_TCTL_RUNMASK, 0x3);\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-LIBC-005").len(), 1, "{findings:?}");
        assert_eq!(find(&findings, "MIGRATE-MISC-001").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-MISC-004").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-MISC-003").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-PROC-006").len(), 1);
    }

    #[test]
    fn sysconf_and_libc_minor() {
        let text = "\
#if __LIBC_MINOR__ <= 5\nint old;\n#endif\n\
#if __LIBC_MINOR__ >= 6\nint newv;\n#endif\n\
int f(void) { return sysconf(_SC_NPROCESSORS_ONLN) == 1; }\n";
        let findings = scan_src(text);
        assert_eq!(find(&findings, "MIGRATE-LIBC-003").len(), 1, "{findings:?}");
        assert_eq!(find(&findings, "MIGRATE-PROC-005").len(), 1);
        assert_eq!(find(&findings, "MIGRATE-PROC-005")[0].node_kind.as_deref(), Some("binary_expression"));
    }

    #[test]
    fn guard_map_tracks_qnx_linux_and_zero() {
        let text = "\
int before;\n\
#ifdef __QNX__\nint in_qnx;\n#else\nint not_qnx;\n#endif\n\
#ifndef __QNX__\nint inverted;\n#endif\n\
#ifdef __linux__\nint linuxonly;\n#endif\n\
#if 0\nint dead;\n#endif\n\
int after;\n";
        let mut starts = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push((i + 1) as u32);
            }
        }
        if starts.len() > 1 && *starts.last().unwrap() as usize == text.len() {
            starts.pop();
        }
        let file = ScannedFile {
            rel_path: "g.c".into(),
            abs_path: "g.c".into(),
            class: FileClass::Source,
            text: text.into(),
            line_starts: starts,
        };
        let g = guard_contexts(&file);
        let at = |needle: &str| {
            let pos = text.find(needle).unwrap();
            g[text[..pos].bytes().filter(|b| *b == b'\n').count()]
        };
        assert_eq!(at("int before"), GuardContext::None);
        assert_eq!(at("int in_qnx"), GuardContext::IfdefQnx);
        assert_eq!(at("int not_qnx"), GuardContext::IfndefQnx);
        assert_eq!(at("int inverted"), GuardContext::IfndefQnx);
        assert_eq!(at("int linuxonly"), GuardContext::IfLinux);
        assert_eq!(at("int dead"), GuardContext::IfZero);
        assert_eq!(at("int after"), GuardContext::None);
    }

    #[test]
    fn findings_carry_guard_context() {
        let text = "#ifdef __QNX__\nvoid f(void) { InterruptAttach(1, h, 0, 0, 0); }\n#endif\n";
        let findings = scan_src(text);
        let hits = find(&findings, "MIGRATE-INT-001");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].guard_context, GuardContext::IfdefQnx);
        assert_eq!(hits[0].line, 2);
    }

    #[test]
    fn absence_gated_patterns() {
        // PROC-004 fires only without POSIX_SPAWN_SETSIGDEF.
        let t1 = "int f(void){ return POSIX_SPAWN_SETSCHEDULER; }\n";
        assert_eq!(find(&scan_src(t1), "MIGRATE-PROC-004").len(), 1);
        let t2 = "int f(void){ return POSIX_SPAWN_SETSCHEDULER | POSIX_SPAWN_SETSIGDEF; }\n";
        assert!(find(&scan_src(t2), "MIGRATE-PROC-004").is_empty());
        // MISC-002 fires only without cycles_per_sec scaling.
        let t3 = "unsigned long long f(void){ return ClockCycles(); }\n";
        assert_eq!(find(&scan_src(t3), "MIGRATE-MISC-002").len(), 1);
        let t4 = "unsigned long long f(void){ return ClockCycles() / SYSPAGE_ENTRY(qtime)->cycles_per_sec; }\n";
        assert!(find(&scan_src(t4), "MIGRATE-MISC-002").is_empty());
    }

    #[test]
    fn ast_engine_skips_non_code_classes() {
        let findings = scan_as("InterruptAttach(1);\n", FileClass::QnxBuildfile);
        assert!(findings.is_empty());
    }

    #[test]
    fn pattern_prefilter_matches_scan_conditions() {
        // Spec 16.5.3: the pre-filter must be an exact superset of
        // each scan arm — absent literals skip, present ones run.
        let none: HashSet<&str> = HashSet::new();
        let some: HashSet<&str> = ["ThreadCtl", "epoll_create1", "sysconf"]
            .into_iter()
            .collect();
        assert!(!query_plausible(&AstQuery::CallExact("mmap"), &some, &[], ""));
        assert!(query_plausible(
            &AstQuery::ThreadCtlRunmaskLiteral,
            &some,
            &[],
            ""
        ));
        assert!(!query_plausible(&AstQuery::DlopenVersionedLibc, &some, &[], ""));
        assert!(query_plausible(
            &AstQuery::SysconfOnlnEqualsOne,
            &some,
            &[],
            ""
        ));
        assert!(query_plausible(&AstQuery::CallPrefix("epoll_"), &some, &[], ""));
        assert!(!query_plausible(&AstQuery::CallPrefix("kqueue"), &some, &[], ""));
        assert!(!query_plausible(&AstQuery::LibcMinorCompare, &none, &[], "int x;\n"));
        assert!(query_plausible(
            &AstQuery::LibcMinorCompare,
            &none,
            &[],
            "#if __LIBC_MINOR__ <= 3\n"
        ));
        let inc = [IncludeHit {
            path: "sys/epoll.h".to_string(),
            angled: true,
            byte_off: 0,
        }];
        assert!(query_plausible(
            &AstQuery::IncludeContains("epoll.h"),
            &none,
            &inc,
            ""
        ));
        assert!(!query_plausible(
            &AstQuery::IncludeContains("kqueue.h"),
            &none,
            &inc,
            ""
        ));
        // End-to-end: a clean file yields no Engine B findings.
        assert!(scan_src("int main(void){ return 0; }\n").is_empty());
    }
}
