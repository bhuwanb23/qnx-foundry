//! Stage 8 — fix application (§5.10).
//!
//! The patcher behind the [`FixEngine`] trait. The production
//! engine, [`PureRustFixEngine`], is structure-aware without needing
//! a C compiler to build: a lexer that skips comments/strings/
//! raw-strings, preprocessor-line awareness, paren/brace matching,
//! and call-argument analysis drive the same five passes as §5.10.3
//! (file-level, includes, platform branches, call sites, statement
//! wraps), plus §5.10.6 linker/build-system edits. Tree-sitter can
//! replace the engine behind the trait on a host with a C compiler;
//! rules and pipeline code do not change.
//!
//! Write-back follows the §5.10.5 contract: edits are applied in
//! memory, the result must pass structural validation (balanced
//! delimiters and preprocessor conditionals), and only then is the
//! file written. A file whose patched text fails validation keeps
//! its original bytes — fixes are rejected, never half-applied.

use std::path::{Path, PathBuf};

use foundry_core::buildsys::BuildSystem;

use crate::detect::DetectionReport;
use crate::rules::{CallReplacement, FixAction, FixPlan, FixPlanItem};
use crate::state::FixStrategy;

// ---------------------------------------------------------------------
// Public engine interface

/// Applies a fix plan to the cloned repository (§5.10.3).
pub trait FixEngine: Send + Sync {
    /// Applies every item in `plan`, returning what happened.
    fn apply(&self, repo: &Path, plan: &FixPlan, ctx: &ApplyContext) -> ApplyReport;
}

/// Everything the engine needs besides the plan.
#[derive(Debug, Clone)]
pub struct ApplyContext {
    /// Active fix strategy (§5.10.7 mixing happens in rule actions).
    pub strategy: FixStrategy,
    /// Generated toolchain/cross file from Stage 4, when there is one.
    pub toolchain_config: Option<PathBuf>,
    /// Stage 3 detection (link fixes need the build-system shape).
    pub detection: DetectionReport,
}

/// One successfully applied fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedFix {
    /// Rule that produced the fix.
    pub rule_id: u32,
    /// File the fix touched (repo-relative; build file for link fixes).
    pub file: String,
    /// Human-readable description for the iteration record/report.
    pub description: String,
}

/// One fix the engine refused to apply (file left unchanged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedFix {
    /// Rule that produced the fix.
    pub rule_id: u32,
    /// File involved.
    pub file: String,
    /// Why it was refused.
    pub reason: String,
}

/// Outcome of one Stage 8 pass over a fix plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    /// Fixes written to disk.
    pub applied: Vec<AppliedFix>,
    /// Fixes refused (manual guidance, unprovable context, invalid
    /// result, overlaps) — the file is untouched for these.
    pub rejected: Vec<RejectedFix>,
    /// Files actually modified on disk.
    pub modified_files: Vec<PathBuf>,
    /// Link flags to add via environment `LDFLAGS` on rebuilds
    /// (env-driven build systems where no file edit applies).
    pub link_flags: Vec<String>,
}

/// Lex cache (§5.16.2): path → (content hash, tokens). Shared
/// across iterations of one porting run; a hit requires the file
/// bytes to hash identically.
pub type LexCache = std::sync::Mutex<
    std::collections::HashMap<std::path::PathBuf, (u64, std::sync::Arc<Vec<Tok>>)>,
>;

fn content_hash(src: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut hasher);
    hasher.finish()
}

/// Lexes with cache lookup (§5.16.2).
fn lex_cached(cache: &LexCache, path: &Path, src: &str) -> std::sync::Arc<Vec<Tok>> {
    let hash = content_hash(src);
    if let Ok(guard) = cache.lock() {
        if let Some((cached_hash, toks)) = guard.get(path) {
            if *cached_hash == hash {
                return toks.clone();
            }
        }
    }
    let toks = std::sync::Arc::new(lex(src));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_path_buf(), (hash, toks.clone()));
    }
    toks
}

/// The pure-Rust structure-aware engine (see module docs).
#[derive(Debug, Default)]
pub struct PureRustFixEngine {
    lex_cache: LexCache,
}

impl PureRustFixEngine {
    /// Creates an engine with an empty lex cache (§5.16.2). The
    /// pipeline builds one engine per run and reuses it across
    /// iterations so unchanged files are not re-lexed.
    pub fn new() -> Self {
        Self::default()
    }
}

impl FixEngine for PureRustFixEngine {
    fn apply(&self, repo: &Path, plan: &FixPlan, ctx: &ApplyContext) -> ApplyReport {
        let mut report = ApplyReport::default();

        // Link/build-system actions first (they edit build files,
        // never source), in plan order.
        for item in plan.items.iter().filter(|i| i.action.is_link_action()) {
            apply_link_item(repo, item, ctx, &mut report);
        }

        // Source-file actions grouped by file (plan order preserved).
        let mut by_file: Vec<(String, Vec<&FixPlanItem>)> = Vec::new();
        for item in plan
            .items
            .iter()
            .filter(|i| !i.action.is_link_action() && i.file != "<linker>")
        {
            match by_file.iter_mut().find(|(f, _)| f == &item.file) {
                Some((_, items)) => items.push(item),
                None => by_file.push((item.file.clone(), vec![item])),
            }
        }
        // Source files are independent (§5.16.1): process them in
        // parallel chunks, then merge in plan order so the report
        // is deterministic regardless of completion order.
        let mut parts: Vec<ApplyReport> = Vec::new();
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        if workers <= 1 || by_file.len() <= 1 {
            for (file, items) in &by_file {
                parts.push(apply_to_file(repo, file, items, &self.lex_cache));
            }
        } else {
            let chunk_size = by_file.len().div_ceil(workers);
            let chunks: Vec<&[(String, Vec<&FixPlanItem>)]> =
                by_file.chunks(chunk_size).collect();
            let chunk_results: Vec<Vec<ApplyReport>> = std::thread::scope(|scope| {
                let handles: Vec<_> = chunks
                    .iter()
                    .map(|chunk| {
                        let cache = &self.lex_cache;
                        scope.spawn(move || {
                            chunk
                                .iter()
                                .map(|(file, items)| apply_to_file(repo, file, items, cache))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap_or_default())
                    .collect()
            });
            parts = chunk_results.into_iter().flatten().collect();
        }
        for mut part in parts {
            report.applied.append(&mut part.applied);
            report.rejected.append(&mut part.rejected);
            report.modified_files.append(&mut part.modified_files);
            report.link_flags.append(&mut part.link_flags);
        }
        report
    }
}

// ---------------------------------------------------------------------
// Lexer

/// Token kinds the patcher distinguishes. Comments, strings, and
/// whitespace never become tokens — that is what keeps include and
/// call searches from matching inside literals (§5.10.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokKind {
    /// Identifier or keyword.
    Ident(String),
    /// Numeric literal (kept whole, rarely inspected).
    Number(String),
    /// Single punctuation character.
    Punct(char),
    /// Whole preprocessor directive line (without the newline).
    Preproc(String),
}

/// One lexical token with its byte span and 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tok {
    /// Token kind.
    pub kind: TokKind,
    /// Byte offset of the first byte.
    pub start: usize,
    /// Byte offset one past the last byte.
    pub end: usize,
    /// 1-based source line.
    pub line: u32,
}

/// Lexes C/C++ source into tokens (see module docs for what is skipped).
pub fn lex(src: &str) -> Vec<Tok> {
    let bytes = src.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0usize;
    let mut line: u32 = 1;
    let mut at_line_start = true;
    while i < bytes.len() {
        let c = bytes[i] as char;
        // Whitespace (tracking lines and line-start state).
        if c == '\n' {
            line += 1;
            at_line_start = true;
            i += 1;
            continue;
        }
        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            continue;
        }
        let start = i;
        let tok_line = line;
        // Comments.
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // Preprocessor directive (only when # opens the line).
        if c == '#' && at_line_start {
            while i < bytes.len() && bytes[i] != b'\n' {
                // Line continuation: backslash-newline stays inside.
                if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    line += 1;
                    i += 2;
                    continue;
                }
                i += 1;
            }
            toks.push(Tok {
                kind: TokKind::Preproc(src[start..i].to_string()),
                start,
                end: i,
                line: tok_line,
            });
            at_line_start = false;
            continue;
        }
        at_line_start = false;
        // String / char literals and C++ raw strings.
        if c == '"'
            || c == '\''
            || (c == 'R' && i + 1 < bytes.len() && bytes[i + 1] == b'"')
        {
            i = skip_literal(src, i, &mut line);
            continue;
        }
        // Identifier.
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            while i < bytes.len() {
                let ch = bytes[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
                    i += 1;
                } else {
                    break;
                }
            }
            toks.push(Tok {
                kind: TokKind::Ident(src[start..i].to_string()),
                start,
                end: i,
                line: tok_line,
            });
            continue;
        }
        // Number.
        if c.is_ascii_digit() {
            while i < bytes.len() {
                let ch = bytes[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '.' {
                    i += 1;
                } else {
                    break;
                }
            }
            toks.push(Tok {
                kind: TokKind::Number(src[start..i].to_string()),
                start,
                end: i,
                line: tok_line,
            });
            continue;
        }
        // Anything else: single-char punctuation.
        i += 1;
        toks.push(Tok {
            kind: TokKind::Punct(c),
            start,
            end: i,
            line: tok_line,
        });
    }
    toks
}

/// Skips a string/char/raw-string literal starting at `i`; returns
/// the index just past it, counting newlines into `line`.
fn skip_literal(src: &str, mut i: usize, line: &mut u32) -> usize {
    let bytes = src.as_bytes();
    // Raw string R"delim( ... )delim"
    if bytes[i] == b'R' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
        let mut j = i + 2;
        while j < bytes.len() && bytes[j] != b'(' {
            j += 1;
        }
        let delim = &src[i + 2..j];
        let closer = format!("){delim}\"");
        match src[j..].find(&closer) {
            Some(pos) => {
                let end = j + pos + closer.len();
                *line += src[i..end].matches('\n').count() as u32;
                return end;
            }
            None => return bytes.len(),
        }
    }
    let quote = bytes[i];
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'\n' => {
                *line += 1;
                return i; // unterminated: resync at the newline
            }
            b if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// Parses a preprocessor token into (directive, rest).
fn parse_preproc(text: &str) -> (String, String) {
    let after_hash = text.trim_start().trim_start_matches('#');
    let after_hash = after_hash.trim_start();
    let word_len = after_hash
        .find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
        .unwrap_or(after_hash.len());
    (
        after_hash[..word_len].to_string(),
        after_hash[word_len..].trim().to_string(),
    )
}

/// Extracts the header path from an `#include` directive body.
fn include_path(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    if let Some(stripped) = rest.strip_prefix('<') {
        stripped.split('>').next().map(str::to_string)
    } else if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().map(str::to_string)
    } else {
        None
    }
}

/// All `#include` directives: (token index, header path).
fn find_includes(toks: &[Tok]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (idx, tok) in toks.iter().enumerate() {
        if let TokKind::Preproc(text) = &tok.kind {
            let (directive, rest) = parse_preproc(text);
            if directive == "include" {
                if let Some(path) = include_path(&rest) {
                    out.push((idx, path));
                }
            }
        }
    }
    out
}

/// Matching close token for the opener at `open_idx` (parens/braces/brackets).
fn matching_close(toks: &[Tok], open_idx: usize) -> Option<usize> {
    let open = match &toks.get(open_idx)?.kind {
        TokKind::Punct('(') => ')',
        TokKind::Punct('{') => '}',
        TokKind::Punct('[') => ']',
        _ => return None,
    };
    let open_ch = match &toks[open_idx].kind {
        TokKind::Punct(c) => *c,
        _ => return None,
    };
    let mut depth = 0i32;
    for (idx, tok) in toks.iter().enumerate().skip(open_idx) {
        if let TokKind::Punct(c) = &tok.kind {
            if *c == open_ch {
                depth += 1;
            } else if *c == open {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
        }
    }
    None
}

/// Splits a call's argument list into trimmed source texts.
fn split_args(src: &str, toks: &[Tok], open_idx: usize, close_idx: usize) -> Vec<String> {
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut arg_start: Option<usize> = None;
    for tok in &toks[open_idx + 1..close_idx] {
        if arg_start.is_none() {
            arg_start = Some(tok.start);
        }
        match &tok.kind {
            TokKind::Punct('(') | TokKind::Punct('[') | TokKind::Punct('{') => depth += 1,
            TokKind::Punct(')') | TokKind::Punct(']') | TokKind::Punct('}') => depth -= 1,
            TokKind::Punct(',') if depth == 0 => {
                let start = arg_start.take().unwrap_or(tok.start);
                args.push(src[start..tok.start].trim().to_string());
            }
            _ => {}
        }
    }
    if let Some(start) = arg_start {
        let end = toks[close_idx].start;
        let text = src[start..end].trim().to_string();
        if !text.is_empty() || !args.is_empty() {
            args.push(text);
        }
    }
    args
}

/// Call sites of `name`: (fn token, open paren, close paren).
/// True when the `name(` occurrence at token `idx` is a declaration
/// or definition header (`static int ev_poll(...)`,
/// `unsigned long long uv_hrtime(...)`, `char *strdup(...)`), not a
/// call site: the token before the name (skipping `*`) is a type
/// keyword. Guarding a declaration in `#ifdef __linux__` would
/// delete the QNX prototype while calls remain (§16.1 finding).
fn is_declaration_site(toks: &[Tok], idx: usize) -> bool {
    fn is_type_word(w: &str) -> bool {
        matches!(
            w,
            "void"
                | "char"
                | "short"
                | "int"
                | "long"
                | "unsigned"
                | "signed"
                | "float"
                | "double"
                | "static"
                | "extern"
                | "typedef"
                | "struct"
                | "union"
                | "enum"
                | "const"
                | "volatile"
                | "bool"
                | "_Bool"
                | "size_t"
                | "ssize_t"
        )
    }
    let mut j = idx;
    while j > 0 {
        match &toks[j - 1].kind {
            TokKind::Punct('*') => j -= 1,
            TokKind::Ident(w) if is_type_word(w) => return true,
            _ => break,
        }
    }
    false
}

fn call_sites(toks: &[Tok], name: &str) -> Vec<(usize, usize, usize)> {
    let mut sites = Vec::new();
    for (idx, tok) in toks.iter().enumerate() {
        if let TokKind::Ident(text) = &tok.kind {
            if text == name {
                if let Some(open) = toks.get(idx + 1) {
                    if open.kind == TokKind::Punct('(') {
                        if let Some(close) = matching_close(toks, idx + 1) {
                            sites.push((idx, idx + 1, close));
                        }
                    }
                }
            }
        }
    }
    sites
}

/// Statement token span `[start, end)` containing token `idx`:
/// from after the previous `;`/`{`/`}` boundary to just past the
/// terminating `;` at nesting depth 0.
fn statement_span(toks: &[Tok], idx: usize) -> (usize, usize) {
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut i = idx;
    while i > 0 {
        match &toks[i - 1].kind {
            TokKind::Punct(')') | TokKind::Punct(']') | TokKind::Punct('}') => depth += 1,
            TokKind::Punct('(') | TokKind::Punct('[') | TokKind::Punct('{') => {
                if depth == 0 {
                    start = i;
                    break;
                }
                depth -= 1;
            }
            TokKind::Punct(';') if depth == 0 => {
                start = i;
                break;
            }
            _ => {}
        }
        i -= 1;
    }
    let mut depth = 0i32;
    let mut end = toks.len();
    for (j, tok) in toks.iter().enumerate().skip(idx) {
        match &tok.kind {
            TokKind::Punct('(') | TokKind::Punct('[') | TokKind::Punct('{') => depth += 1,
            TokKind::Punct(')') | TokKind::Punct(']') => {
                depth -= 1;
                if depth < 0 {
                    // Overshot the enclosing parens (call inside a
                    // condition): the statement continues there, so
                    // stop instead of running to EOF.
                    end = j;
                    break;
                }
            }
            TokKind::Punct('}') => {
                if depth <= 0 {
                    end = j;
                    break;
                }
                depth -= 1;
            }
            TokKind::Punct(';') if depth == 0 => {
                end = j + 1;
                break;
            }
            _ => {}
        }
    }
    (start, end)
}

/// Byte offset of the start of the line containing `byte`.
fn line_start(src: &str, byte: usize) -> usize {
    src[..byte.min(src.len())].rfind('\n').map(|p| p + 1).unwrap_or(0)
}

/// Structural validation (§5.10.5's reparse check, lexer's version):
/// balanced `(){}[]` and `#if…#endif` nesting, ending at zero.
pub fn validate_structure(src: &str) -> Result<(), String> {
    let toks = lex(src);
    let (mut paren, mut brace, mut bracket) = (0i32, 0i32, 0i32);
    let mut cond_depth = 0i32;
    for tok in &toks {
        match &tok.kind {
            TokKind::Punct('(') => paren += 1,
            TokKind::Punct(')') => paren -= 1,
            TokKind::Punct('{') => brace += 1,
            TokKind::Punct('}') => brace -= 1,
            TokKind::Punct('[') => bracket += 1,
            TokKind::Punct(']') => bracket -= 1,
            TokKind::Preproc(text) => {
                let (directive, _) = parse_preproc(text);
                match directive.as_str() {
                    "if" | "ifdef" | "ifndef" => cond_depth += 1,
                    "elif" | "else" => {
                        if cond_depth < 1 {
                            return Err(format!(
                                "#{} without #if at line {}",
                                directive, tok.line
                            ));
                        }
                    }
                    "endif" => {
                        cond_depth -= 1;
                        if cond_depth < 0 {
                            return Err(format!("#endif without #if at line {}", tok.line));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if paren < 0 || brace < 0 || bracket < 0 {
            return Err(format!("unbalanced delimiter before line {}", tok.line));
        }
    }
    if paren != 0 || brace != 0 || bracket != 0 {
        return Err(format!(
            "unbalanced delimiters at EOF: parens {paren}, braces {brace}, brackets {bracket}"
        ));
    }
    if cond_depth != 0 {
        return Err(format!("unterminated preprocessor conditional (depth {cond_depth})"));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Edit generation

/// One byte-range replacement on the original source text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

/// Where a call sits relative to its statement (§5.10.4).
#[derive(Debug, Clone, PartialEq, Eq)]
enum CallContext {
    /// The call is the whole statement (result discarded).
    BareStatement,
    /// `lhs = call(…)` (optionally a declaration).
    Assignment {
        /// LHS variable name (last identifier before `=`).
        lhs: String,
    },
    /// Call nested in an expression (argument, condition, return…).
    Nested,
}

fn analyze_context(src: &str, toks: &[Tok], fn_idx: usize) -> CallContext {
    let _ = src;
    // Walk backwards from the call. `)`/`]`/`}` raise the depth,
    // `(`/`[`/`{` lower it. An opener met at depth 0 means the call
    // sits inside parentheses (a condition or another call's
    // arguments) → Nested. A `;`/`{`/`}` at depth 0 is the statement
    // boundary; tokens between it and the call decide
    // Assignment vs BareStatement.
    let mut depth = 0i32;
    let mut stmt_start = 0usize;
    let mut i = fn_idx;
    while i > 0 {
        match &toks[i - 1].kind {
            TokKind::Punct(')') | TokKind::Punct(']') => depth += 1,
            TokKind::Punct('}') => {
                if depth == 0 {
                    stmt_start = i;
                    break;
                }
                depth += 1;
            }
            TokKind::Punct('(') | TokKind::Punct('[') => {
                if depth == 0 {
                    return CallContext::Nested;
                }
                depth -= 1;
            }
            TokKind::Punct('{') => {
                if depth == 0 {
                    stmt_start = i;
                    break;
                }
                depth -= 1;
            }
            TokKind::Punct(';') if depth == 0 => {
                stmt_start = i;
                break;
            }
            _ => {}
        }
        i -= 1;
    }
    let prefix = &toks[stmt_start..fn_idx];
    if prefix.iter().any(|t| t.kind == TokKind::Punct('=')) {
        // LHS variable = last identifier before the first '='.
        let eq_pos = prefix.iter().position(|t| t.kind == TokKind::Punct('='));
        let lhs = prefix[..eq_pos.unwrap_or(prefix.len())]
            .iter()
            .rev()
            .find_map(|t| match &t.kind {
                TokKind::Ident(name) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "_foundry_tmp".into());
        return CallContext::Assignment { lhs };
    }
    if prefix.is_empty() {
        CallContext::BareStatement
    } else {
        // `return f(…)` and anything else with a prefix is a nested
        // value position.
        CallContext::Nested
    }
}

/// Insertion point for file-level additions (pass 1): start of the
/// first `#include` line, else of the first token's line.
fn file_level_insert_pos(src: &str, toks: &[Tok]) -> usize {
    if let Some((idx, _)) = find_includes(toks).first() {
        return line_start(src, toks[*idx].start);
    }
    match toks.first() {
        Some(first) => line_start(src, first.start),
        None => 0,
    }
}

fn indent_of(src: &str, byte: usize) -> String {
    let start = line_start(src, byte);
    src[start..byte].to_string()
}

/// Generates the flag-application statements for a temp fd variable.
fn flag_statements(temp: &str, flags_text: &str, both_ends: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let nonblock = if let Some(arr) = both_ends {
        vec![
            format!("fcntl({arr}[0], F_SETFL, fcntl({arr}[0], F_GETFL, 0) | O_NONBLOCK);"),
            format!("fcntl({arr}[1], F_SETFL, fcntl({arr}[1], F_GETFL, 0) | O_NONBLOCK);"),
        ]
    } else if flags_text.contains("SOCK_NONBLOCK") {
        vec![format!(
            "fcntl({temp}, F_SETFL, fcntl({temp}, F_GETFL, 0) | O_NONBLOCK);"
        )]
    } else {
        Vec::new()
    };
    out.extend(nonblock);
    let cloexec = if let Some(arr) = both_ends {
        vec![
            format!("fcntl({arr}[0], F_SETFD, fcntl({arr}[0], F_GETFD, 0) | FD_CLOEXEC);"),
            format!("fcntl({arr}[1], F_SETFD, fcntl({arr}[1], F_GETFD, 0) | FD_CLOEXEC);"),
        ]
    } else if flags_text.contains("SOCK_CLOEXEC") {
        vec![format!(
            "fcntl({temp}, F_SETFD, fcntl({temp}, F_GETFD, 0) | FD_CLOEXEC);"
        )]
    } else {
        Vec::new()
    };
    out.extend(cloexec);
    out
}

/// Statement-expression wrapping inner statements + final value expr.
fn stmt_expr(statements: &[String], value: &str) -> String {
    let mut out = String::from("({ ");
    for stmt in statements {
        out.push_str(stmt);
        out.push(' ');
    }
    out.push_str(value);
    out.push_str("; })");
    out
}

/// Replacement for one `ReplaceCall` at one call site. Returns edits
/// against the original source (call span and/or whole statement).
fn replace_call_edits(
    src: &str,
    toks: &[Tok],
    kind: CallReplacement,
    fn_idx: usize,
    open_idx: usize,
    close_idx: usize,
) -> Result<Vec<Edit>, String> {
    let args = split_args(src, toks, open_idx, close_idx);
    let call_start = toks[fn_idx].start;
    let call_end = toks[close_idx].end;
    let (stmt_start_tok, stmt_end_tok) = statement_span(toks, fn_idx);
    let stmt_start = toks[stmt_start_tok].start;
    let stmt_end = toks[stmt_end_tok - 1].end;
    let context = analyze_context(src, toks, fn_idx);

    let need_args = |n: usize| -> Result<(), String> {
        if args.len() != n {
            Err(format!(
                "expected {n} arguments, found {}; refusing to guess",
                args.len()
            ))
        } else {
            Ok(())
        }
    };

    match kind {
        CallReplacement::Accept4 => {
            need_args(4)?;
            let core = format!("accept({}, {}, {})", args[0], args[1], args[2]);
            let flags = flag_statements("_foundry_fd", &args[3], None);
            match &context {
                CallContext::BareStatement => {
                    let mut text =
                        format!("int _foundry_fd = {core}; if (_foundry_fd >= 0) {{ ");
                    for s in &flags {
                        text.push_str(s);
                        text.push(' ');
                    }
                    text.push('}');
                    Ok(vec![Edit {
                        start: stmt_start,
                        end: stmt_end,
                        text,
                    }])
                }
                CallContext::Assignment { lhs } => {
                    let mut edits = vec![Edit {
                        start: call_start,
                        end: call_end,
                        text: core,
                    }];
                    if !flags.is_empty() {
                        let body = flags
                            .iter()
                            .map(|s| s.replace("_foundry_fd", lhs))
                            .collect::<Vec<_>>()
                            .join(" ");
                        edits.push(Edit {
                            start: stmt_end,
                            end: stmt_end,
                            text: format!(" if ({lhs} >= 0) {{ {body} }}"),
                        });
                    }
                    Ok(edits)
                }
                CallContext::Nested => {
                    let mut stmts = vec![format!("int _foundry_fd = {core};")];
                    if !flags.is_empty() {
                        let body = flags.join(" ");
                        stmts.push(format!("if (_foundry_fd >= 0) {{ {body} }}"));
                    }
                    Ok(vec![Edit {
                        start: call_start,
                        end: call_end,
                        text: stmt_expr(&stmts, "_foundry_fd"),
                    }])
                }
            }
        }
        CallReplacement::Pipe2 => {
            need_args(2)?;
            let core = format!("pipe({})", args[0]);
            let flags = flag_statements("_foundry_rc", &args[1], Some(&args[0]));
            match &context {
                CallContext::BareStatement => {
                    let mut text = format!("int _foundry_rc = {core}; if (_foundry_rc == 0) {{ ");
                    for s in &flags {
                        text.push_str(s);
                        text.push(' ');
                    }
                    text.push('}');
                    Ok(vec![Edit {
                        start: stmt_start,
                        end: stmt_end,
                        text,
                    }])
                }
                CallContext::Assignment { lhs } => {
                    let mut edits = vec![Edit {
                        start: call_start,
                        end: call_end,
                        text: core,
                    }];
                    if !flags.is_empty() {
                        let body = flags
                            .iter()
                            .map(|s| s.replace("_foundry_rc", lhs))
                            .collect::<Vec<_>>()
                            .join(" ");
                        edits.push(Edit {
                            start: stmt_end,
                            end: stmt_end,
                            text: format!(" if ({lhs} == 0) {{ {body} }}"),
                        });
                    }
                    Ok(edits)
                }
                CallContext::Nested => {
                    let mut stmts = vec![format!("int _foundry_rc = {core};")];
                    if !flags.is_empty() {
                        let body = flags.join(" ");
                        stmts.push(format!("if (_foundry_rc == 0) {{ {body} }}"));
                    }
                    Ok(vec![Edit {
                        start: call_start,
                        end: call_end,
                        text: stmt_expr(&stmts, "_foundry_rc"),
                    }])
                }
            }
        }
        CallReplacement::Getrandom => {
            need_args(3)?;
            let expr = stmt_expr(
                &[
                    "int _foundry_fd = open(\"/dev/urandom\", O_RDONLY);".into(),
                    "ssize_t _foundry_n = 0;".into(),
                    format!(
                        "if (_foundry_fd >= 0) {{ while (_foundry_n < (ssize_t)({0})) {{ \
                         ssize_t _foundry_r = read(_foundry_fd, (char *)({1}) + _foundry_n, \
                         ({0}) - (size_t)_foundry_n); if (_foundry_r <= 0) break; \
                         _foundry_n += _foundry_r; }} close(_foundry_fd); }}",
                        args[1], args[0]
                    ),
                ],
                "_foundry_n",
            );
            Ok(vec![Edit {
                start: call_start,
                end: call_end,
                text: expr,
            }])
        }
        CallReplacement::Sendfile => {
            need_args(4)?;
            // args: out_fd, in_fd, offset*, count. Statement
            // expression; offset argument is ignored (documented in
            // the applied-fix description).
            let expr = stmt_expr(
                &[
                    "char _foundry_buf[8192];".into(),
                    "ssize_t _foundry_total = 0;".into(),
                    format!(
                        concat!(
                            "while (_foundry_total < (ssize_t)({count})) {{ ",
                            "ssize_t _foundry_r = read({in_fd}, _foundry_buf, ",
                            "sizeof(_foundry_buf) < (size_t)({count} - _foundry_total) ? ",
                            "sizeof(_foundry_buf) : (size_t)({count} - _foundry_total)); ",
                            "if (_foundry_r <= 0) break; ",
                            "ssize_t _foundry_w = 0; ",
                            "while (_foundry_w < _foundry_r) {{ ",
                            "ssize_t _n = write({out_fd}, _foundry_buf + _foundry_w, ",
                            "(size_t)(_foundry_r - _foundry_w)); ",
                            "if (_n <= 0) break; _foundry_w += _n; }} ",
                            "if (_foundry_w < _foundry_r) break; ",
                            "_foundry_total += _foundry_r; }}",
                        ),
                        count = args[3],
                        in_fd = args[1],
                        out_fd = args[0],
                    ),
                ],
                "_foundry_total",
            );
            Ok(vec![Edit {
                start: call_start,
                end: call_end,
                text: expr,
            }])
        }
        CallReplacement::MemfdCreate => {
            need_args(2)?;
            let expr = stmt_expr(
                &[
                    "char _foundry_tmpl[] = \"/tmp/foundry-memfd-XXXXXX\";".into(),
                    "int _foundry_fd = mkstemp(_foundry_tmpl);".into(),
                    "if (_foundry_fd >= 0) { unlink(_foundry_tmpl); }".into(),
                ],
                "_foundry_fd",
            );
            Ok(vec![Edit {
                start: call_start,
                end: call_end,
                text: expr,
            }])
        }
        CallReplacement::SchedSetAffinity => {
            need_args(3)?;
            if context == CallContext::Nested {
                return Err("sched_setaffinity replacement needs statement context".into());
            }
            let orig_stmt = &src[stmt_start..stmt_end];
            // sched_setaffinity(pid, size, mask): the RUNMASK
            // value is the cpu_set mask — args[2], not the size
            // argument args[1] (§16.1 Abseil finding).
            let qnx_stmt = format!(
                "ThreadCtl(_NTO_TCTL_RUNMASK, (void *)({}), 0)",
                args[2]
            );
            let qnx_full = replace_span_text(orig_stmt, src, call_start - stmt_start, call_end - stmt_start, &qnx_stmt);
            Ok(vec![Edit {
                start: stmt_start,
                end: stmt_end,
                text: format!("#ifdef __QNX__\n{qnx_full}\n#else\n{orig_stmt}\n#endif"),
            }])
        }
        CallReplacement::PthreadSetnameNp => {
            if args.len() == 2 {
                return Err("already the two-argument QNX form".into());
            }
            need_args(3)?;
            if context == CallContext::Nested {
                return Err("pthread_setname_np replacement needs statement context".into());
            }
            let orig_stmt = &src[stmt_start..stmt_end];
            let qnx_call = format!("pthread_setname_np({}, {})", args[0], args[1]);
            let qnx_full = replace_span_text(orig_stmt, src, call_start - stmt_start, call_end - stmt_start, &qnx_call);
            Ok(vec![Edit {
                start: stmt_start,
                end: stmt_end,
                text: format!("#ifdef __QNX__\n{qnx_full}\n#else\n{orig_stmt}\n#endif"),
            }])
        }
        CallReplacement::OpenTmpfile => {
            // The call site found `open`; the O_TMPFILE token check
            // happened in the caller.
            let expr = stmt_expr(
                &[
                    "char _foundry_tmpl[] = \"/tmp/foundry-tmp-XXXXXX\";".into(),
                    "int _foundry_fd = mkstemp(_foundry_tmpl);".into(),
                    "if (_foundry_fd >= 0) { unlink(_foundry_tmpl); }".into(),
                ],
                "_foundry_fd",
            );
            Ok(vec![Edit {
                start: call_start,
                end: call_end,
                text: expr,
            }])
        }
    }
}

fn replace_span_text(text: &str, _src: &str, start: usize, end: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..start]);
    out.push_str(replacement);
    out.push_str(&text[end..]);
    out
}

/// Edits for one plan item against one file's current text/tokens.
/// `Err` is the rejection reason (file stays unchanged for this item).
fn item_edits(
    src: &str,
    toks: &[Tok],
    item: &FixPlanItem,
) -> Result<Vec<Edit>, String> {
    match &item.action {
        FixAction::AddShimInclude { header } => {
            if find_includes(toks)
                .iter()
                .any(|(_, p)| p == header)
            {
                return Err(format!("{header} already included"));
            }
            let pos = file_level_insert_pos(src, toks);
            Ok(vec![Edit {
                start: pos,
                end: pos,
                text: format!("#include <{header}>\n"),
            }])
        }
        FixAction::InsertDefineBeforeIncludes { name } => {
            let pos = file_level_insert_pos(src, toks);
            Ok(vec![Edit {
                start: pos,
                end: pos,
                text: format!("#define {name}\n"),
            }])
        }
        FixAction::InsertDefineGuard { name, value } => {
            // Idempotent: a re-matched rule (error persisted in the
            // last rebuild) must not stack duplicate guards.
            if src.contains(&format!("#define {name} ")) || src.contains(&format!("#define {name}\n")) {
                return Ok(Vec::new());
            }
            let pos = file_level_insert_pos(src, toks);
            Ok(vec![Edit {
                start: pos,
                end: pos,
                text: format!("#ifndef {name}\n#define {name} {value}\n#endif\n"),
            }])
        }
        FixAction::ReplaceInclude { from, to } => {
            let found = find_includes(toks)
                .into_iter()
                .find(|(_, p)| p == from);
            match found {
                Some((idx, _)) => {
                    let tok = &toks[idx];
                    Ok(vec![Edit {
                        start: tok.start,
                        end: tok.end,
                        text: format!("#include <{to}>"),
                    }])
                }
                None => Err(format!("no #include <{from}> found to replace")),
            }
        }
        FixAction::GuardInclude { guard, header } => {
            let header = header.clone().unwrap_or_default();
            let found = find_includes(toks)
                .into_iter()
                .find(|(_, p)| *p == header);
            match found {
                Some((idx, _)) => Ok(guard_wrap_edits(src, toks, idx, guard)),
                None => Err(format!("no #include <{header}> found to guard")),
            }
        }
        FixAction::GuardIncludeAndCalls { function, guard } => {
            let mut edits = Vec::new();
            // Guard the include if present (header unknown here: the
            // first include whose path mentions the function family
            // is left alone; call-site guards are the substance).
            for (fn_idx, open_idx, close_idx) in call_sites(toks, function) {
                let (s, e) = statement_span(toks, fn_idx);
                let _ = (open_idx, close_idx);
                edits.extend(wrap_span_edits(src, toks, s, e, guard, None));
            }
            if edits.is_empty() {
                Err(format!("no {function}() call sites found to guard"))
            } else {
                Ok(edits)
            }
        }
        FixAction::InsertStubs { guard, header, stubs } => {
            let Some((idx, _)) = find_includes(toks)
                .into_iter()
                .find(|(_, p)| p == header)
            else {
                return Err(format!("no #include <{header}> found"));
            };
            let mut edits = guard_wrap_edits(src, toks, idx, guard);
            let tok = &toks[idx];
            let mut stub_text = String::new();
            for stub in stubs {
                stub_text.push_str(stub);
                stub_text.push('\n');
            }
            edits.push(Edit {
                start: tok.end,
                end: tok.end,
                text: format!("\n#endif\n{stub_text}"),
            });
            // guard_wrap_edits already adds its own #endif after the
            // include; drop that trailing insertion duplication by
            // keeping only the wrapper's opening + our combined one:
            // wrapper edits are [insert-before, insert-after]; rebuild:
            edits.truncate(1);
            edits.push(Edit {
                start: tok.end,
                end: tok.end,
                text: format!("\n#endif\n{stub_text}"),
            });
            Ok(edits)
        }
        FixAction::AddElifQnxBranch => add_elif_branch_edits(src, toks),
        FixAction::WrapStatement { guard } => {
            // Token on the diagnostic line → its statement.
            let Some(tok_idx) = toks.iter().position(|t| t.line == item.line) else {
                return Err(format!("no token on line {}", item.line));
            };
            let (s, e) = statement_span(toks, tok_idx);
            wrap_span_edits_result(src, toks, s, e, guard)
        }
        FixAction::GuardCallSites {
            function,
            guard,
            else_zero,
        } => {
            let sites = call_sites(toks, function);
            if sites.is_empty() {
                return Err(format!("no {function}() call sites found"));
            }
            let mut edits = Vec::new();
            for (fn_idx, _open_idx, close_idx) in sites {
                if is_declaration_site(toks, fn_idx) {
                    continue;
                }
                let (s, e) = statement_span(toks, fn_idx);
                let else_text = if *else_zero {
                    let stmt_text = &src[toks[s].start..toks[e - 1].end];
                    let rel_start = toks[fn_idx].start - toks[s].start;
                    let rel_end = toks[close_idx].end - toks[s].start;
                    Some(replace_span_text(stmt_text, src, rel_start, rel_end, "0"))
                } else {
                    None
                };
                edits.extend(wrap_span_edits(src, toks, s, e, guard, else_text.as_deref()));
            }
            Ok(edits)
        }
        FixAction::ReplaceCall { kind } => {
            let fn_name = match kind {
                CallReplacement::Accept4 => "accept4",
                CallReplacement::Pipe2 => "pipe2",
                CallReplacement::Getrandom => "getrandom",
                CallReplacement::Sendfile => "sendfile",
                CallReplacement::MemfdCreate => "memfd_create",
                CallReplacement::SchedSetAffinity => "sched_setaffinity",
                CallReplacement::PthreadSetnameNp => "pthread_setname_np",
                CallReplacement::OpenTmpfile => "open",
            };
            let sites = call_sites(toks, fn_name);
            if sites.is_empty() {
                return Err(format!("no {fn_name}() call sites found"));
            }
            let mut edits = Vec::new();
            let mut rejected: Option<String> = None;
            for (fn_idx, open_idx, close_idx) in sites {
                if *kind == CallReplacement::OpenTmpfile {
                    let args_text = &src[toks[open_idx].end..toks[close_idx].start];
                    if !args_text.contains("O_TMPFILE") {
                        continue;
                    }
                }
                match replace_call_edits(src, toks, *kind, fn_idx, open_idx, close_idx) {
                    Ok(mut site_edits) => edits.append(&mut site_edits),
                    Err(reason) => rejected = Some(reason),
                }
            }
            if edits.is_empty() {
                Err(rejected.unwrap_or_else(|| "no applicable call sites".into()))
            } else {
                Ok(edits)
            }
        }
        FixAction::Manual { guidance } => Err(format!("manual fix required: {guidance}")),
        link => Err(format!("link action {} is not a source edit", link_kind_name(link))),
    }
}

fn link_kind_name(action: &FixAction) -> &'static str {
    match action {
        FixAction::AddLinkFlag(_) => "add-link-flag",
        FixAction::RemoveLinkFlag(_) => "remove-link-flag",
        FixAction::StripLinkFlags(_) => "strip-link-flags",
        FixAction::ToolchainInject => "toolchain-inject",
        _ => "source",
    }
}

/// Edits wrapping an include directive line in a guard.
fn guard_wrap_edits(src: &str, toks: &[Tok], include_tok: usize, guard: &str) -> Vec<Edit> {
    let tok = &toks[include_tok];
    let line_start = line_start(src, tok.start);
    let indent = indent_of(src, tok.start);
    vec![
        Edit {
            start: line_start,
            end: line_start,
            text: format!("{indent}#ifdef {guard}\n"),
        },
        Edit {
            start: tok.end,
            end: tok.end,
            text: "\n#endif".to_string(),
        },
    ]
}

/// Edits wrapping a statement token span; `else_text` (statement with
/// the call replaced) adds an `#else` branch when present.
fn wrap_span_edits(
    src: &str,
    toks: &[Tok],
    start_tok: usize,
    end_tok: usize,
    guard: &str,
    else_text: Option<&str>,
) -> Vec<Edit> {
    let stmt_start = toks[start_tok].start;
    let stmt_end = toks[end_tok - 1].end;
    let line_start = line_start(src, stmt_start);
    // Directives must start a line. When only whitespace precedes the
    // statement, insert at the line start with that indent; when code
    // shares the line, break to a new line at the statement itself.
    let prefix = &src[line_start..stmt_start];
    let (insert_pos, indent, header) = if prefix.trim().is_empty() {
        (
            line_start,
            prefix.to_string(),
            format!("{}#ifdef {guard}\n", prefix),
        )
    } else {
        (stmt_start, String::new(), format!("\n#ifdef {guard}\n"))
    };
    let mut edits = vec![Edit {
        start: insert_pos,
        end: insert_pos,
        text: header,
    }];
    // The trailing newline matters: anything following on the same
    // line would be swallowed by the directive line (`#endif }`
    // loses the brace).
    let after = match else_text {
        Some(else_stmt) => format!("\n{indent}#else\n{indent}{else_stmt}\n{indent}#endif\n"),
        None => "\n#endif\n".to_string(),
    };
    edits.push(Edit {
        start: stmt_end,
        end: stmt_end,
        text: after,
    });
    edits
}

fn wrap_span_edits_result(
    src: &str,
    toks: &[Tok],
    start_tok: usize,
    end_tok: usize,
    guard: &str,
) -> Result<Vec<Edit>, String> {
    let stmt_start = toks[start_tok].start;
    // Preprocessor directives must open their own line: if code
    // precedes the statement on the same line, refuse.
    let line_start = line_start(src, stmt_start);
    if !src[line_start..stmt_start].trim().is_empty() {
        return Err("statement shares its line with preceding code; refusing to wrap".into());
    }
    Ok(wrap_span_edits(src, toks, start_tok, end_tok, guard, None))
}

/// Pass 3: insert `#elif defined(__QNX__)` into the first `__linux__`
/// conditional block that lacks a QNX branch.
fn add_elif_branch_edits(src: &str, toks: &[Tok]) -> Result<Vec<Edit>, String> {
    #[derive(Debug)]
    struct Frame {
        is_linux: bool,
        has_qnx: bool,
        insert_at: Option<usize>,
        /// The branch currently being scanned is a linux branch
        /// (`#ifdef __linux__` body or `#elif ...__linux__...`).
        /// The QNX `#elif` must be inserted when this branch ENDS,
        /// not at the first `#elif` seen (§16.1 Abseil finding:
        /// `#elif defined(__linux__)` branches were split).
        in_linux_branch: bool,
    }
    let mut stack: Vec<Frame> = Vec::new();
    let mut fallback: Option<usize> = None;
    for tok in toks {
        let TokKind::Preproc(text) = &tok.kind else {
            continue;
        };
        let (directive, rest) = parse_preproc(text);
        match directive.as_str() {
            "if" | "ifdef" | "ifndef" => {
                let linux_cond = rest.contains("__linux__") || text.contains("__linux__");
                stack.push(Frame {
                    is_linux: linux_cond,
                    has_qnx: rest.contains("__QNX__"),
                    insert_at: None,
                    in_linux_branch: linux_cond && directive != "ifndef",
                });
            }
            "elif" | "else" => {
                if let Some(frame) = stack.last_mut() {
                    if rest.contains("__QNX__") {
                        frame.has_qnx = true;
                    }
                    // Leaving a linux branch (the #elif/#else line
                    // itself is not a linux branch): record the
                    // insertion point exactly once.
                    if frame.in_linux_branch
                        && !rest.contains("__linux__")
                        && frame.insert_at.is_none()
                    {
                        frame.insert_at = Some(line_start(src, tok.start));
                    }
                    frame.in_linux_branch =
                        rest.contains("__linux__") && !rest.contains("__QNX__");
                }
            }
            "endif" => {
                if let Some(frame) = stack.pop() {
                    if frame.is_linux && !frame.has_qnx {
                        let at = frame
                            .insert_at
                            .unwrap_or_else(|| line_start(src, tok.start));
                        fallback = Some(at);
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    match fallback {
        Some(byte) => Ok(vec![Edit {
            start: byte,
            end: byte,
            text: "#elif defined(__QNX__)\n/* TODO(foundry): QNX-specific implementation */\n"
                .to_string(),
        }]),
        None => {
            // Block may run to EOF without #endif in this excerpt,
            // or no __linux__ block exists at all.
            if let Some(frame) = stack
                .iter()
                .find(|f| f.is_linux && !f.has_qnx)
            {
                let at = frame.insert_at.unwrap_or(src.len());
                Ok(vec![Edit {
                    start: at,
                    end: at,
                    text: "#elif defined(__QNX__)\n/* TODO(foundry): QNX-specific implementation */\n"
                        .to_string(),
                }])
            } else {
                Err("no __linux__ conditional block without a __QNX__ branch found".into())
            }
        }
    }
}

fn describe(item: &FixPlanItem) -> String {
    match &item.action {
        FixAction::ReplaceInclude { from, to } => {
            format!("rule {}: replaced <{from}> with <{to}>", item.rule_id)
        }
        FixAction::GuardInclude { guard, header } => format!(
            "rule {}: guarded #include <{}> with #ifdef {guard}",
            item.rule_id,
            header.as_deref().unwrap_or("?")
        ),
        FixAction::AddShimInclude { header } => {
            format!("rule {}: added shim include <{header}>", item.rule_id)
        }
        FixAction::InsertDefineGuard { name, value } => {
            format!("rule {}: added #ifndef guard defining {name} as {value}", item.rule_id)
        }
        FixAction::InsertDefineBeforeIncludes { name } => {
            format!("rule {}: added #define {name} before includes", item.rule_id)
        }
        FixAction::AddElifQnxBranch => {
            format!("rule {}: added #elif defined(__QNX__) branch", item.rule_id)
        }
        FixAction::WrapStatement { guard } => {
            format!("rule {}: wrapped statement in #ifdef {guard}", item.rule_id)
        }
        FixAction::GuardCallSites { function, guard, .. } => {
            format!("rule {}: guarded {function}() call sites with #ifdef {guard}", item.rule_id)
        }
        FixAction::GuardIncludeAndCalls { function, guard } => format!(
            "rule {}: guarded {function}() usage with #ifdef {guard}",
            item.rule_id
        ),
        FixAction::ReplaceCall { kind } => format!(
            "rule {}: replaced call via {} pattern",
            item.rule_id,
            match kind {
                CallReplacement::Accept4 => "accept4",
                CallReplacement::Pipe2 => "pipe2",
                CallReplacement::Getrandom => "getrandom",
                CallReplacement::Sendfile => "sendfile",
                CallReplacement::MemfdCreate => "memfd_create",
                CallReplacement::SchedSetAffinity => "sched_setaffinity",
                CallReplacement::PthreadSetnameNp => "pthread_setname_np",
                CallReplacement::OpenTmpfile => "open/O_TMPFILE",
            }
        ),
        FixAction::InsertStubs { header, .. } => {
            format!("rule {}: guarded <{header}> and inserted stubs", item.rule_id)
        }
        FixAction::Manual { .. } => format!("rule {}: manual fix", item.rule_id),
        link => format!("rule {}: {}", item.rule_id, link_kind_name(link)),
    }
}

/// Applies all plan items for one source file (§5.10.5 write-back).
fn apply_to_file(
    repo: &Path,
    rel_file: &str,
    items: &[&FixPlanItem],
    lex_cache: &LexCache,
) -> ApplyReport {
    let mut report = ApplyReport::default();
    let path = repo.join(rel_file);
    let src = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            for item in items {
                report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: rel_file.to_string(),
                    reason: format!("could not read file: {e}"),
                });
            }
            return report;
        }
    };
    let toks = lex_cached(lex_cache, &path, &src);

    // Generate edits per item; overlaps reject the later item.
    let mut accepted: Vec<(&FixPlanItem, Vec<Edit>)> = Vec::new();
    let mut occupied: Vec<(usize, usize)> = Vec::new();
    for item in items {
        match item_edits(&src, &toks, item) {
            Ok(edits) => {
                let overlaps = edits.iter().any(|e| {
                    occupied
                        .iter()
                        .any(|(s, en)| e.start < *en && *s < e.end)
                });
                if overlaps {
                    report.rejected.push(RejectedFix {
                        rule_id: item.rule_id,
                        file: rel_file.to_string(),
                        reason: "overlaps an earlier edit in this file".into(),
                    });
                    continue;
                }
                for e in &edits {
                    occupied.push((e.start, e.end));
                }
                accepted.push((item, edits));
            }
            Err(reason) => report.rejected.push(RejectedFix {
                rule_id: item.rule_id,
                file: rel_file.to_string(),
                reason,
            }),
        }
    }
    if accepted.is_empty() {
        return report;
    }

    // Apply bottom-up on the in-memory text.
    let mut all_edits: Vec<Edit> = accepted.iter().flat_map(|(_, e)| e.clone()).collect();
    all_edits.sort_by(|a, b| b.start.cmp(&a.start));
    let mut new_text = src.clone();
    for edit in &all_edits {
        new_text.replace_range(edit.start..edit.end, &edit.text);
    }

    if let Err(reason) = validate_structure(&new_text) {
        for (item, _) in accepted {
            report.rejected.push(RejectedFix {
                rule_id: item.rule_id,
                file: rel_file.to_string(),
                reason: format!("patched text failed structural validation: {reason}"),
            });
        }
        return report;
    }

    if let Err(e) = std::fs::write(&path, &new_text) {
        for (item, _) in accepted {
            report.rejected.push(RejectedFix {
                rule_id: item.rule_id,
                file: rel_file.to_string(),
                reason: format!("could not write file: {e}"),
            });
        }
        return report;
    }

    report.modified_files.push(path);
    for (item, _) in accepted {
        report.applied.push(AppliedFix {
            rule_id: item.rule_id,
            file: rel_file.to_string(),
            description: describe(item),
        });
    }
    report
}

// ---------------------------------------------------------------------
// Link / build-system fixes (§5.10.6)

fn apply_link_item(repo: &Path, item: &FixPlanItem, ctx: &ApplyContext, report: &mut ApplyReport) {
    let system = ctx.detection.system();
    match &item.action {
        FixAction::ToolchainInject => {
            match &ctx.toolchain_config {
                Some(path) => {
                    let text = std::fs::read_to_string(path).unwrap_or_default();
                    if text.contains("CMAKE_SYSTEM_NAME QNX") {
                        report.applied.push(AppliedFix {
                            rule_id: item.rule_id,
                            file: "<build>".into(),
                            description: format!(
                                "rule {}: QNX toolchain file already injected via \
                                 -DCMAKE_TOOLCHAIN_FILE (CMAKE_SYSTEM_NAME=QNX)",
                                item.rule_id
                            ),
                        });
                    } else if text.is_empty() {
                        report.rejected.push(RejectedFix {
                            rule_id: item.rule_id,
                            file: "<build>".into(),
                            reason: "toolchain file missing or unreadable".into(),
                        });
                    } else {
                        report.rejected.push(RejectedFix {
                            rule_id: item.rule_id,
                            file: "<build>".into(),
                            reason: "toolchain file does not set CMAKE_SYSTEM_NAME QNX".into(),
                        });
                    }
                }
                None => report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "<build>".into(),
                    reason: "no toolchain file was generated in Stage 4".into(),
                }),
            }
        }
        FixAction::AddLinkFlag(flag) => {
            apply_link_flag(repo, system, ctx, report, item, flag, true)
        }
        FixAction::RemoveLinkFlag(flag) => {
            apply_link_flag(repo, system, ctx, report, item, flag, false)
        }
        FixAction::StripLinkFlags(flags) => {
            if ctx.strategy == FixStrategy::Shim {
                // §5.10.6 shim mode: strip via variables in the
                // generated toolchain file.
                match &ctx.toolchain_config {
                    Some(path) => {
                        let mut text = std::fs::read_to_string(path).unwrap_or_default();
                        text.push_str("\n# foundry: strip Linux-only libs (shim mode, rule 36)\n");
                        for flag in flags {
                            let var = flag.trim_start_matches('-');
                            text.push_str(&format!(
                                "string(REPLACE \"-{var}\" \"\" CMAKE_EXE_LINKER_FLAGS \"${{CMAKE_EXE_LINKER_FLAGS}}\")\n"
                            ));
                            text.push_str(&format!(
                                "string(REPLACE \"-{var}\" \"\" CMAKE_SHARED_LINKER_FLAGS \"${{CMAKE_SHARED_LINKER_FLAGS}}\")\n"
                            ));
                        }
                        match std::fs::write(path, &text) {
                            Ok(()) => {
                                report.modified_files.push(path.clone());
                                report.applied.push(AppliedFix {
                                    rule_id: item.rule_id,
                                    file: "<build>".into(),
                                    description: format!(
                                        "rule {}: strip {} via toolchain variable overrides",
                                        item.rule_id,
                                        flags.join(" ")
                                    ),
                                });
                            }
                            Err(e) => report.rejected.push(RejectedFix {
                                rule_id: item.rule_id,
                                file: "<build>".into(),
                                reason: format!("could not extend toolchain file: {e}"),
                            }),
                        }
                    }
                    None => report.rejected.push(RejectedFix {
                        rule_id: item.rule_id,
                        file: "<build>".into(),
                        reason: "no toolchain file for shim-mode stripping".into(),
                    }),
                }
            } else {
                for flag in flags {
                    apply_link_flag(repo, system, ctx, report, item, flag, false);
                }
            }
        }
        _ => {}
    }
}

fn apply_link_flag(
    repo: &Path,
    system: BuildSystem,
    ctx: &ApplyContext,
    report: &mut ApplyReport,
    item: &FixPlanItem,
    flag: &str,
    add: bool,
) {
    let verb = if add { "added" } else { "removed" };
    match system {
        BuildSystem::Cmake => {
            let path = repo.join("CMakeLists.txt");
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    report.rejected.push(RejectedFix {
                        rule_id: item.rule_id,
                        file: "CMakeLists.txt".into(),
                        reason: format!("could not read CMakeLists.txt: {e}"),
                    });
                    return;
                }
            };
            match edit_cmake_link_libs(&text, flag, add) {
                Ok(new_text) => {
                    if std::fs::write(&path, &new_text).is_ok() {
                        if !report.modified_files.contains(&path) {
                            report.modified_files.push(path);
                        }
                        report.applied.push(AppliedFix {
                            rule_id: item.rule_id,
                            file: "CMakeLists.txt".into(),
                            description: format!(
                                "rule {}: {verb} {flag} in target_link_libraries",
                                item.rule_id
                            ),
                        });
                    }
                }
                Err(reason) => report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "CMakeLists.txt".into(),
                    reason,
                }),
            }
        }
        BuildSystem::Make => {
            let makefile = ["Makefile", "GNUmakefile", "makefile"]
                .iter()
                .map(|n| repo.join(n))
                .find(|p| p.is_file());
            let Some(path) = makefile else {
                report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "Makefile".into(),
                    reason: "no Makefile found".into(),
                });
                return;
            };
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    report.rejected.push(RejectedFix {
                        rule_id: item.rule_id,
                        file: "Makefile".into(),
                        reason: format!("could not read Makefile: {e}"),
                    });
                    return;
                }
            };
            match edit_make_ldflags(&text, flag, add) {
                Ok(new_text) => {
                    if std::fs::write(&path, &new_text).is_ok() {
                        if !report.modified_files.contains(&path) {
                            report.modified_files.push(path);
                        }
                        report.applied.push(AppliedFix {
                            rule_id: item.rule_id,
                            file: "Makefile".into(),
                            description: format!(
                                "rule {}: {verb} {flag} in LDFLAGS",
                                item.rule_id
                            ),
                        });
                    }
                }
                Err(reason) => report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "Makefile".into(),
                    reason,
                }),
            }
        }
        BuildSystem::Meson => {
            let Some(path) = &ctx.toolchain_config else {
                report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "<build>".into(),
                    reason: "no Meson cross file from Stage 4".into(),
                });
                return;
            };
            let text = std::fs::read_to_string(path).unwrap_or_default();
            match edit_meson_link_args(&text, flag, add) {
                Some(new_text) => {
                    if std::fs::write(path, &new_text).is_ok() {
                        if !report.modified_files.contains(path) {
                            report.modified_files.push(path.clone());
                        }
                        report.applied.push(AppliedFix {
                            rule_id: item.rule_id,
                            file: "<build>".into(),
                            description: format!(
                                "rule {}: {verb} {flag} in Meson cross-file link_args",
                                item.rule_id
                            ),
                        });
                    }
                }
                None => report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "<build>".into(),
                    reason: "cross file has no link_args entry to edit".into(),
                }),
            }
        }
        BuildSystem::Autotools | BuildSystem::Direct => {
            if add {
                if !report.link_flags.iter().any(|f| f == flag) {
                    report.link_flags.push(flag.to_string());
                }
                report.applied.push(AppliedFix {
                    rule_id: item.rule_id,
                    file: "<build>".into(),
                    description: format!(
                        "rule {}: {verb} {flag} via LDFLAGS environment on rebuild",
                        item.rule_id
                    ),
                });
            } else {
                report.rejected.push(RejectedFix {
                    rule_id: item.rule_id,
                    file: "<build>".into(),
                    reason: format!(
                        "{flag} is set inside the project build, not via LDFLAGS; manual removal required"
                    ),
                });
            }
        }
    }
}

/// Adds/removes a lib token inside every `target_link_libraries(…)`
/// call in CMakeLists text. Add falls back to a trailing
/// `link_libraries(<flag>)` when no call exists.
fn edit_cmake_link_libs(text: &str, flag: &str, add: bool) -> Result<String, String> {
    let toks = lex(text);
    let mut spans: Vec<(usize, usize)> = Vec::new(); // byte ranges inside parens
    for (idx, tok) in toks.iter().enumerate() {
        if let TokKind::Ident(name) = &tok.kind {
            if name == "target_link_libraries" {
                if let Some(open) = toks.get(idx + 1) {
                    if open.kind == TokKind::Punct('(') {
                        if let Some(close) = matching_close(&toks, idx + 1) {
                            spans.push((toks[idx + 1].end, toks[close].start));
                        }
                    }
                }
            }
        }
    }
    if spans.is_empty() {
        if add {
            let mut out = text.to_string();
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("\nlink_libraries({flag})\n"));
            return Ok(out);
        }
        return Err("no target_link_libraries() call found".into());
    }
    let mut out = text.to_string();
    let mut found = false;
    // Dedupe across every target_link_libraries() call in the file
    // (§16.1 Mosquitto finding: three identical -lsocket copies).
    // If the flag is already linked by any target, or has just been
    // added by this run, do not add it again.
    let already_anywhere = spans
        .iter()
        .any(|(s, e)| text[*s..*e].split_whitespace().any(|t| t == flag));
    let mut added = false;
    for (start, end) in spans.iter().rev() {
        let inner = &text[*start..*end];
        if add {
            if already_anywhere || added || inner.split_whitespace().any(|t| t == flag) {
                found = true;
                continue;
            }
            let insertion = format!(" {flag}");
            out.replace_range(*start..*end, &format!("{inner}{insertion}"));
            added = true;
            found = true;
        } else if inner.split_whitespace().any(|t| t == flag) {
            let kept: Vec<&str> = inner
                .split_whitespace()
                .filter(|t| *t != flag)
                .collect();
            out.replace_range(*start..*end, &format!(" {} ", kept.join(" ")));
            found = true;
        }
    }
    if found {
        Ok(out)
    } else {
        Err(format!("{flag} not present in any target_link_libraries()"))
    }
}

/// Adds/removes a flag on `LDFLAGS` lines in Makefile text.
fn edit_make_ldflags(text: &str, flag: &str, add: bool) -> Result<String, String> {
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut found = false;
    for line in lines.iter_mut() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("LDFLAGS") {
            if add {
                if !line.split_whitespace().any(|t| t == flag) {
                    line.push(' ');
                    line.push_str(flag);
                }
                found = true;
            } else if line.split_whitespace().any(|t| t == flag) {
                let kept: Vec<&str> = line
                    .split_whitespace()
                    .filter(|t| *t != flag)
                    .collect();
                *line = kept.join(" ");
                found = true;
            }
        }
    }
    if found {
        let mut out = lines.join("\n");
        if text.ends_with('\n') {
            out.push('\n');
        }
        return Ok(out);
    }
    if add {
        let mut out = text.to_string();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("LDFLAGS += {flag}\n"));
        Ok(out)
    } else {
        Err(format!("{flag} not present on any LDFLAGS line"))
    }
}

/// Adds/removes a flag inside the Meson cross file's `link_args`.
fn edit_meson_link_args(text: &str, flag: &str, add: bool) -> Option<String> {
    let start = text.find("link_args")?;
    let rest = &text[start..];
    let open = rest.find('[')?;
    let close = rest.find(']')?;
    let inner = &rest[open + 1..close];
    let new_inner = if add {
        if inner.contains(&format!("'{flag}'")) {
            return Some(text.to_string());
        }
        format!("{inner}, '{flag}'")
    } else {
        let kept: Vec<&str> = inner
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty() && *p != format!("'{flag}'"))
            .collect();
        format!(" {}", kept.join(", "))
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start + open + 1]);
    out.push_str(&new_inner);
    out.push_str(&rest[close..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::detect_build_systems;
    use crate::rules::{FixPlanItem, RuleCategory};
    use std::collections::HashMap;

    fn item(rule_id: u32, file: &str, line: u32, action: FixAction) -> FixPlanItem {
        FixPlanItem {
            rule_id,
            diagnostic_id: 0,
            file: file.into(),
            line,
            action,
            captures: HashMap::new(),
        }
    }

    fn apply(repo: &Path, items: Vec<FixPlanItem>, strategy: FixStrategy) -> ApplyReport {
        let detection = detect_build_systems(repo);
        let ctx = ApplyContext {
            strategy,
            toolchain_config: None,
            detection,
        };
        let plan = FixPlan {
            items,
            unresolved: Vec::new(),
            suppressed: Vec::new(),
            suppressed_by_guard: Vec::new(),
            conflicts_dropped: Vec::new(),
        };
        PureRustFixEngine::new().apply(repo, &plan, &ctx)
    }

    fn write(dir: &Path, rel: &str, contents: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    fn read(dir: &Path, rel: &str) -> String {
        std::fs::read_to_string(dir.join(rel)).unwrap()
    }

    #[test]
    fn replace_include_inside_ifdef_and_whitespace() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#if defined(HAVE_EPOLL)\n#  include    <sys/epoll.h>\n#endif\nconst char *s = \"#include <sys/epoll.h>\";\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                5,
                "src/a.c",
                2,
                FixAction::ReplaceInclude {
                    from: "sys/epoll.h".into(),
                    to: "qnxcompat/epoll.h".into(),
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(text.contains("#include <qnxcompat/epoll.h>"), "{text}");
        // The string-literal fake include is untouched.
        assert!(text.contains("\"#include <sys/epoll.h>\""), "{text}");
    }

    #[test]
    fn guard_include_wraps_directive() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#include <sys/prctl.h>\nint x;\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                10,
                "src/a.c",
                1,
                FixAction::GuardInclude {
                    guard: "__linux__".into(),
                    header: Some("sys/prctl.h".into()),
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert_eq!(
            text,
            "#ifdef __linux__\n#include <sys/prctl.h>\n#endif\nint x;\n"
        );
    }

    #[test]
    fn accept4_all_three_contexts() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "int a(void){ int fd = accept4(s, 0, 0, SOCK_NONBLOCK); return fd; }\n\
             int b(void){ accept4(s, 0, 0, SOCK_CLOEXEC); return 0; }\n\
             int c(void){ if (accept4(s, 0, 0, SOCK_NONBLOCK) >= 0) return 1; return 0; }\n\
             int d(void){ return process(accept4(s, 0, 0, 0)); }\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                15,
                "src/a.c",
                1,
                FixAction::ReplaceCall {
                    kind: CallReplacement::Accept4,
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(!text.contains("accept4("), "{text}");
        assert!(text.contains("fd = accept("), "{text}");
        assert!(text.contains("O_NONBLOCK"), "{text}");
        assert!(text.contains("FD_CLOEXEC"), "{text}");
        assert!(text.contains("({ "), "{text}", );
        assert!(validate_structure(&text).is_ok(), "{text}");
    }

    #[test]
    fn pipe2_and_setsockopt_wrap() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "int f(void){ int p[2]; if (pipe2(p, SOCK_NONBLOCK) == 0) return p[0]; return -1; }\n\
             void g(void){ setsockopt(fd, IPPROTO_TCP, TCP_FASTOPEN, &v, sizeof(v)); }\n",
        );
        let report = apply(
            tmp.path(),
            vec![
                item(
                    16,
                    "src/a.c",
                    1,
                    FixAction::ReplaceCall {
                        kind: CallReplacement::Pipe2,
                    },
                ),
                item(
                    20,
                    "src/a.c",
                    2,
                    FixAction::WrapStatement {
                        guard: "TCP_FASTOPEN".into(),
                    },
                ),
            ],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 2, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(text.contains("pipe(p)"), "{text}");
        assert!(text.contains("#ifdef TCP_FASTOPEN"), "{text}");
        assert!(validate_structure(&text).is_ok(), "{text}");
    }

    #[test]
    fn define_guard_and_elif_insertion_positions() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "// header comment\n#include <stdio.h>\n#ifdef __linux__\nint l(void){return 1;}\n#else\nint l(void){return 0;}\n#endif\n",
        );
        let report = apply(
            tmp.path(),
            vec![
                item(
                    33,
                    "src/a.c",
                    2,
                    FixAction::InsertDefineGuard {
                        name: "CLOCK_MONOTONIC_RAW".into(),
                        value: "CLOCK_MONOTONIC".into(),
                    },
                ),
                item(24, "src/a.c", 3, FixAction::AddElifQnxBranch),
            ],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 2, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        let guard_pos = text.find("#ifndef CLOCK_MONOTONIC_RAW").unwrap();
        let include_pos = text.find("#include <stdio.h>").unwrap();
        assert!(guard_pos < include_pos, "{text}");
        assert!(text.contains("#elif defined(__QNX__)"), "{text}");
        assert!(validate_structure(&text).is_ok(), "{text}");
    }

    #[test]
    fn elif_qnx_branch_not_duplicated_when_already_present() {
        // §5.17.3: a file that already has QNX support must not
        // gain a second `#elif defined(__QNX__)` branch.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#if defined(__linux__)\nint l(void){return 1;}\n#elif defined(__QNX__)\nint l(void){return 2;}\n#else\nint l(void){return 0;}\n#endif\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(24, "src/a.c", 1, FixAction::AddElifQnxBranch)],
            FixStrategy::Patch,
        );
        let text = read(tmp.path(), "src/a.c");
        assert_eq!(
            text.matches("#elif defined(__QNX__)").count(),
            1,
            "duplicate QNX branch inserted: {text}"
        );
        // The existing branch is untouched (item may apply as a
        // no-op edit or be rejected — either way exactly one).
        let _ = report;
    }

    #[test]
    fn shim_mode_adds_include_and_leaves_calls() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#include <sys/socket.h>\nint f(void){ return accept4(s,0,0,0); }\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                15,
                "src/a.c",
                2,
                FixAction::AddShimInclude {
                    header: "qnxcompat/misc.h".into(),
                },
            )],
            FixStrategy::Shim,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(text.contains("#include <qnxcompat/misc.h>"), "{text}");
        assert!(text.contains("accept4(s,0,0,0)"), "{text}");
    }

    #[test]
    fn cmake_and_make_link_edits() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "project(d)\ntarget_link_libraries(d -lpthread foo)\n",
        );
        let report = apply(
            tmp.path(),
            vec![
                item(
                    2,
                    "<linker>",
                    0,
                    FixAction::RemoveLinkFlag("-lpthread".into()),
                ),
                item(1, "<linker>", 0, FixAction::AddLinkFlag("-lsocket".into())),
            ],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 2, "{report:?}");
        let text = read(tmp.path(), "CMakeLists.txt");
        assert!(!text.contains("-lpthread"), "{text}");
        assert!(text.contains("-lsocket"), "{text}");

        let tmp2 = tempfile::tempdir().unwrap();
        write(tmp2.path(), "Makefile", "LDFLAGS = -lm\nall: demo\n");
        let report = apply(
            tmp2.path(),
            vec![item(1, "<linker>", 0, FixAction::AddLinkFlag("-lsocket".into()))],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        assert!(read(tmp2.path(), "Makefile").contains("-lsocket"));
    }

    #[test]
    fn sched_setaffinity_uses_mask_argument_not_size() {
        // §16.1 Abseil finding: args[2] is the cpu_set mask;
        // args[1] is the size and produced a nonsense RUNMASK.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "void f(void)\n{\n    sched_setaffinity(0, sizeof(set), &set);\n}\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                14,
                "src/a.c",
                1,
                FixAction::ReplaceCall {
                    kind: CallReplacement::SchedSetAffinity,
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(
            text.contains("ThreadCtl(_NTO_TCTL_RUNMASK, (void *)(&set), 0)"),
            "{text}"
        );
    }

    #[test]
    fn guard_call_sites_skips_declarations() {
        // §16.1 finding: wrapping the prototype in #ifdef __linux__
        // deletes the declaration while call sites remain.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "static int ev_poll(int fd);\nint main(void) { return ev_poll(3); }\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(
                5,
                "src/a.c",
                1,
                FixAction::GuardCallSites {
                    function: "ev_poll".into(),
                    guard: "__linux__".into(),
                    else_zero: false,
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(text.starts_with("static int ev_poll"), "{text}");
        assert!(text.contains("#ifdef __linux__"), "{text}");
    }

    #[test]
    fn elif_branch_inserted_after_last_linux_branch() {
        // §16.1 Abseil finding: with an `#elif defined(__linux__)`
        // branch present, the QNX branch goes after it, not
        // between the two linux branches.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#ifdef __linux__\nint a;\n#elif defined(__linux__)\nint b;\n#else\nint c;\n#endif\n",
        );
        let report = apply(
            tmp.path(),
            vec![item(24, "src/a.c", 1, FixAction::AddElifQnxBranch)],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        let b_pos = text.find("int b;").expect("b branch kept");
        let qnx_pos = text
            .find("#elif defined(__QNX__)")
            .expect("qnx branch inserted");
        let c_pos = text.find("int c;").expect("else branch kept");
        assert!(b_pos < qnx_pos && qnx_pos < c_pos, "{text}");
    }

    #[test]
    fn cmake_add_link_flag_dedupes_across_targets() {
        // §16.1 Mosquitto finding: one copy per file, not per
        // target_link_libraries() call, and idempotent on re-run.
        let text = "add_library(a a.c)\ntarget_link_libraries(a m)\nadd_library(b b.c)\ntarget_link_libraries(b m)\n";
        let out = edit_cmake_link_libs(text, "-lsocket", true).unwrap();
        assert_eq!(out.matches("-lsocket").count(), 1, "{out}");
        let out2 = edit_cmake_link_libs(&out, "-lsocket", true).unwrap();
        assert_eq!(out2.matches("-lsocket").count(), 1, "{out2}");
    }

    #[test]
    fn wrong_arg_count_rejected_file_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let original = "int f(void){ return accept4(s, 0); }\n";
        write(tmp.path(), "src/a.c", original);
        let report = apply(
            tmp.path(),
            vec![item(
                15,
                "src/a.c",
                1,
                FixAction::ReplaceCall {
                    kind: CallReplacement::Accept4,
                },
            )],
            FixStrategy::Patch,
        );
        assert!(report.applied.is_empty(), "{report:?}");
        assert_eq!(report.rejected.len(), 1);
        assert_eq!(read(tmp.path(), "src/a.c"), original);
    }

    #[test]
    fn manual_action_rejected_with_guidance() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "src/a.c", "int x;\n");
        let report = apply(
            tmp.path(),
            vec![item(
                12,
                "src/a.c",
                1,
                FixAction::Manual {
                    guidance: "use mutexes".into(),
                },
            )],
            FixStrategy::Shim,
        );
        assert!(report.applied.is_empty());
        assert!(report.rejected[0].reason.contains("use mutexes"));
    }

    #[test]
    fn validate_structure_detects_imbalance() {
        assert!(validate_structure("int f(void){ return 1; }\n").is_ok());
        assert!(validate_structure("int f(void){ return 1;\n").is_err());
        assert!(validate_structure("#ifdef X\nint a;\n").is_err());
        assert!(validate_structure("#endif\n").is_err());
        assert!(validate_structure("const char *s = \"}{\";\n").is_ok());
    }

    #[test]
    fn guard_call_sites_else_zero() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "unsigned long f(void){ return getauxval(AT_PAGESZ); }\n",
        );
        // `return` prefix makes it nested; GuardCallSites wraps the
        // whole statement regardless of context.
        let report = apply(
            tmp.path(),
            vec![item(
                31,
                "src/a.c",
                1,
                FixAction::GuardCallSites {
                    function: "getauxval".into(),
                    guard: "__linux__".into(),
                    else_zero: true,
                },
            )],
            FixStrategy::Patch,
        );
        assert_eq!(report.applied.len(), 1, "{report:?}");
        let text = read(tmp.path(), "src/a.c");
        assert!(text.contains("#ifdef __linux__"), "{text}");
        assert!(text.contains("#else"), "{text}");
        assert!(text.contains("return 0"), "{text}");
        assert!(validate_structure(&text).is_ok(), "{text}");
    }

    #[test]
    fn category_of_link_items() {
        assert!(FixAction::AddLinkFlag("-lsocket".into()).is_link_action());
        assert!(!FixAction::AddElifQnxBranch.is_link_action());
        let _ = RuleCategory::Linker; // keep import honest in tests
    }

    #[test]
    fn perf_apply_100_items_across_50_files_parallel() {
        // §5.16.3 target: <5s for 100 patches across 50 files on an
        // SDP host; debug-build bound here is 4× looser.
        let tmp = tempfile::tempdir().unwrap();
        let mut items = Vec::new();
        for i in 0..50 {
            let file = format!("src/f{i}.c");
            write(
                tmp.path(),
                &file,
                &format!(
                    "#include <sys/socket.h>\nint f{i}(void){{ int fd = accept4(s, 0, 0, SOCK_NONBLOCK); return fd; }}\n"
                ),
            );
            items.push(item(
                15,
                &file,
                2,
                FixAction::ReplaceCall {
                    kind: CallReplacement::Accept4,
                },
            ));
            items.push(item(
                17,
                &file,
                2,
                FixAction::InsertDefineGuard {
                    name: "SOCK_NONBLOCK".into(),
                    value: "0".into(),
                },
            ));
        }
        let start = std::time::Instant::now();
        let report = apply(tmp.path(), items, FixStrategy::Patch);
        let elapsed = start.elapsed();
        assert_eq!(report.modified_files.len(), 50, "{report:?}");
        assert!(report.applied.len() >= 50, "{report:?}");
        assert!(elapsed.as_secs() < 20, "apply took {elapsed:?}");
    }
}
