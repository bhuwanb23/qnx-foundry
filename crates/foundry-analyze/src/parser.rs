//! §7.1.1 buildfile parser: hand-written single-pass parser over
//! logical lines (continuations joined), producing the ABT with
//! panic-mode error recovery, `%include` grafting with cycle
//! detection, and `%define`/`%ifdef` evaluation that lints both
//! branches (non-taken-branch nodes are stamped `conditional`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::abt::{
    AttributeSet, BuildfileRoot, DefaultsSection, FileEntry, ImageSection, NodeMeta, OtherSection,
    ParseError, ParseOutcome, ScriptSection, Section, ServiceInvocation,
};

/// One logical line after continuation joining.
struct LogicalLine {
    text: String,
    physical_start: u32,
    logical_no: u32,
}

fn logical_lines(text: &str) -> Vec<LogicalLine> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut start = 0u32;
    let mut continuing = false;
    for (i, raw) in text.lines().enumerate() {
        let phys = i as u32 + 1;
        if !continuing {
            start = phys;
        }
        let trimmed_end = raw.trim_end();
        if let Some(stripped) = trimmed_end.strip_suffix('\\') {
            buf.push_str(stripped);
            continuing = true;
        } else {
            buf.push_str(raw);
            out.push(LogicalLine {
                text: std::mem::take(&mut buf),
                physical_start: start,
                logical_no: 0, // filled below
            });
            continuing = false;
        }
    }
    if continuing && !buf.is_empty() {
        out.push(LogicalLine {
            text: buf,
            physical_start: start,
            logical_no: 0,
        });
    }
    for (i, l) in out.iter_mut().enumerate() {
        l.logical_no = i as u32 + 1;
    }
    out
}

/// Strip a `#` comment that starts outside quotes and attribute
/// brackets (comments only after attribute parsing, §7.1.1).
fn strip_comment(line: &str) -> &str {
    let mut in_s = false;
    let mut in_d = false;
    let mut bracket = 0i32;
    let mut prev_ws = true; // start of line counts
    for (i, ch) in line.char_indices() {
        match ch {
            '\'' if !in_d => in_s = !in_s,
            '"' if !in_s => in_d = !in_d,
            '[' if !in_s && !in_d => bracket += 1,
            ']' if !in_s && !in_d => bracket -= 1,
            '#' if !in_s && !in_d && bracket <= 0 && prev_ws => {
                return &line[..i];
            }
            _ => {}
        }
        prev_ws = ch.is_whitespace();
    }
    line
}

/// Quote-aware whitespace tokenization (quotes removed).
fn tokenize(line: &str) -> Vec<String> {
    let mut toks = Vec::new();
    let mut cur = String::new();
    let mut in_s = false;
    let mut in_d = false;
    let mut has = false;
    for ch in line.chars() {
        match ch {
            '\'' if !in_d => {
                in_s = !in_s;
                has = true;
            }
            '"' if !in_s => {
                in_d = !in_d;
                has = true;
            }
            c if c.is_whitespace() && !in_s && !in_d => {
                if has {
                    toks.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        toks.push(cur);
    }
    toks
}

/// Parse whitespace-separated attribute tokens (`key=value`,
/// `+flag`, bare flag/type words). Comma-joined tails after a
/// value (`uid=0,gid=0`) are re-queued as further tokens, and
/// `abilities=a,b` splits into multiple abilities.
fn parse_attr_tokens(tokens: &[String], raw: &str) -> AttributeSet {
    let mut attrs = AttributeSet {
        raw: raw.to_string(),
        ..Default::default()
    };
    let mut queue: Vec<String> = tokens.to_vec();
    let mut i = 0;
    while i < queue.len() {
        let tok = queue[i].clone();
        i += 1;
        apply_attr_token(&mut attrs, &tok, &mut queue, i);
    }
    attrs
}

fn apply_attr_token(
    attrs: &mut AttributeSet,
    tok: &str,
    queue: &mut Vec<String>,
    insert_at: usize,
) {
    let tok = tok.trim().trim_end_matches(',');
    if tok.is_empty() {
        return;
    }
    let (flag_only, body) = match tok.strip_prefix('+') {
        Some(rest) => (true, rest),
        None => (false, tok),
    };
    if let Some(eq) = body.find('=') {
        let key = &body[..eq];
        let mut value = &body[eq + 1..];
        // Comma-joined following attributes: uid=0,gid=0
        if key != "abilities" {
            if let Some(comma) = value.find(',') {
                let tail = value[comma + 1..].to_string();
                value = &value[..comma];
                if !tail.is_empty() {
                    queue.insert(insert_at, tail);
                }
            }
        }
        apply_attr_value(attrs, key, value);
        return;
    }
    let _ = flag_only;
    match body {
        "setuid" => attrs.setuid = true,
        "optional" | "opt" => attrs.optional = true,
        "followlink" => attrs.followlink = true,
        "executable" | "data" | "link" => attrs.type_ = Some(body.to_string()),
        _ => {}
    }
}

fn apply_attr_value(attrs: &mut AttributeSet, key: &str, value: &str) {
    match key {
        "uid" => attrs.uid = value.trim().parse().ok(),
        "gid" => attrs.gid = value.trim().parse().ok(),
        "perms" | "mode" => {
            attrs.perms = u32::from_str_radix(value.trim(), 8).ok();
        }
        "type" => attrs.type_ = Some(value.trim().to_string()),
        "abilities" | "ability" => {
            for a in value.split(',') {
                let a = a.trim();
                if !a.is_empty() {
                    attrs.abilities.push(a.to_string());
                }
            }
        }
        "priority" | "prio" => attrs.priority = value.trim().parse().ok(),
        "scheduler" | "sched" => attrs.scheduler = Some(value.trim().to_string()),
        "cpu" => attrs.cpu = Some(value.trim().to_string()),
        "optional" | "opt" => attrs.optional = matches!(value.trim(), "1" | "true"),
        "followlink" => attrs.followlink = matches!(value.trim(), "1" | "true"),
        "setuid" => attrs.setuid = matches!(value.trim(), "1" | "true"),
        _ => {}
    }
}

pub(crate) fn merge_attrs(into: &mut AttributeSet, from: AttributeSet) {
    if from.uid.is_some() {
        into.uid = from.uid;
    }
    if from.gid.is_some() {
        into.gid = from.gid;
    }
    if from.perms.is_some() {
        into.perms = from.perms;
    }
    if from.type_.is_some() {
        into.type_ = from.type_;
    }
    into.abilities.extend(from.abilities);
    if from.priority.is_some() {
        into.priority = from.priority;
    }
    if from.scheduler.is_some() {
        into.scheduler = from.scheduler;
    }
    if from.cpu.is_some() {
        into.cpu = from.cpu;
    }
    into.optional |= from.optional;
    into.followlink |= from.followlink;
    into.setuid |= from.setuid;
}

/// Extract `[...]` attribute blocks from a line (outside quotes).
/// Returns merged attrs, the line with blocks removed, or `None`
/// for an unterminated block.
fn extract_attributes(line: &str) -> Option<(AttributeSet, String)> {
    let mut merged = AttributeSet::default();
    let mut rest = String::with_capacity(line.len());
    let mut chars: Vec<(usize, char)> = line.char_indices().collect();
    chars.push((line.len(), '\0'));
    let mut in_s = false;
    let mut in_d = false;
    let mut block: Option<String> = None;
    for &(_, ch) in &chars {
        if block.is_some() {
            if ch == ']' {
                let content = block.take().unwrap();
                let toks: Vec<String> = content.split_whitespace().map(str::to_string).collect();
                let raw = format!("[{content}]");
                merge_attrs(&mut merged, parse_attr_tokens(&toks, &raw));
                rest.push(' ');
            } else if ch != '\0' {
                block.as_mut().unwrap().push(ch);
            }
            continue;
        }
        match ch {
            '\'' if !in_d => {
                in_s = !in_s;
                rest.push(ch);
            }
            '"' if !in_s => {
                in_d = !in_d;
                rest.push(ch);
            }
            '[' if !in_s && !in_d => {
                block = Some(String::new());
            }
            c if c != '\0' => {
                rest.push(c);
            }
            _ => {}
        }
    }
    if block.is_some() {
        return None;
    }
    Some((merged, rest))
}

/// `NAME=VALUE` assignment at line start (no whitespace in NAME).
fn assignment_of(code: &str) -> Option<(String, String)> {
    let eq = code.find('=')?;
    let name = &code[..eq];
    if name.is_empty()
        || name
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_'))
        || name
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
    {
        return None;
    }
    Some((name.to_string(), code[eq + 1..].trim().to_string()))
}

struct CondFrame {
    parent_active: bool,
    cond_true: bool,
    in_else: bool,
}

enum Ctx {
    None,
    Image(usize),
    Script(usize),
    Defaults(usize),
    Other(usize),
}

struct Parser {
    root: BuildfileRoot,
    errors: Vec<ParseError>,
    include_chain: Vec<PathBuf>,
    seen_files: HashSet<PathBuf>,
    sources: HashMap<String, String>,
    logical_lines: usize,
    defines: HashSet<String>,
}

impl Parser {
    fn active(frames: &[CondFrame]) -> bool {
        match frames.last() {
            None => true,
            Some(f) => f.parent_active && (if f.in_else { !f.cond_true } else { f.cond_true }),
        }
    }

    fn err(&mut self, file: &str, line: &LogicalLine, raw: &str, expected: &str, found: &str) {
        self.errors.push(ParseError {
            file: file.to_string(),
            physical_line: line.physical_start,
            logical_line: line.logical_no,
            raw: raw.to_string(),
            expected: expected.to_string(),
            found: found.to_string(),
        });
    }

    // Recursive include grafting carries parser state (section
    // context + conditional stamp) alongside the file identity.
    #[allow(clippy::too_many_arguments)]
    fn parse_file(
        &mut self,
        fs_path: &Path,
        display: String,
        text: String,
        depth: u32,
        stack: &mut Vec<PathBuf>,
        ctx: &mut Ctx,
        parent_conditional: bool,
    ) {
        // Grafting semantics (§7.1.1): an included file inherits
        // the includer's current section (and non-taken-branch
        // stamp); section headers inside it switch context for
        // what follows, exactly as textual inclusion would.
        self.sources.insert(display.clone(), text.clone());
        let display_path = PathBuf::from(&display);
        if self.seen_files.insert(display_path.clone()) {
            self.include_chain.push(display_path);
        }
        stack.push(
            fs_path
                .canonicalize()
                .unwrap_or_else(|_| fs_path.to_path_buf()),
        );

        let lines = logical_lines(&text);
        self.logical_lines += lines.len();
        let mut frames: Vec<CondFrame> = Vec::new();
        let mut recovering = false;

        for line in &lines {
            let code_full = strip_comment(&line.text);
            let code_trim = code_full.trim();
            if code_trim.is_empty() {
                recovering = false; // blank-line sync point
                continue;
            }
            let is_directive = code_trim.starts_with('%');
            let is_sectionish = code_trim.starts_with('[');
            if recovering && !is_directive && !is_sectionish {
                continue;
            }
            recovering = false;

            let meta = |conditional: bool| {
                NodeMeta::new(
                    display.clone(),
                    line.physical_start,
                    line.logical_no,
                    conditional,
                    depth,
                )
            };
            let conditional = parent_conditional || !Self::active(&frames);

            // --- directives -------------------------------------------------
            if is_directive {
                let body = &code_trim[1..];
                let mut parts = body.splitn(2, char::is_whitespace);
                let word = parts.next().unwrap_or("");
                let rest = parts.next().unwrap_or("").trim();
                match word {
                    "include" => {
                        let inc = rest.trim_matches(|c| c == '<' || c == '>' || c == '"');
                        let base_dir = fs_path.parent().unwrap_or(Path::new("."));
                        let candidate = base_dir.join(inc);
                        let resolved = if candidate.exists() {
                            candidate
                        } else {
                            PathBuf::from(inc)
                        };
                        let canon = resolved.canonicalize().unwrap_or_else(|_| resolved.clone());
                        if stack.contains(&canon) {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "include without a cycle",
                                "circular %include",
                            );
                            recovering = true;
                        } else {
                            match std::fs::read_to_string(&resolved) {
                                Ok(child_text) => {
                                    let child_display = resolved.display().to_string();
                                    self.parse_file(
                                        &resolved,
                                        child_display,
                                        child_text,
                                        depth + 1,
                                        stack,
                                        ctx,
                                        conditional,
                                    );
                                }
                                Err(e) => {
                                    self.err(
                                        &display,
                                        line,
                                        code_trim,
                                        "readable %include file",
                                        &format!("cannot read '{inc}': {e}"),
                                    );
                                    recovering = true;
                                }
                            }
                        }
                    }
                    "define" => {
                        let name = rest.split_whitespace().next().unwrap_or("");
                        if !name.is_empty() {
                            self.defines.insert(name.to_string());
                        }
                    }
                    "ifdef" | "ifndef" => {
                        let name = rest.split_whitespace().next().unwrap_or("");
                        let defined = self.defines.contains(name);
                        let cond_true = if word == "ifdef" { defined } else { !defined };
                        let parent_active = Self::active(&frames);
                        frames.push(CondFrame {
                            parent_active,
                            cond_true,
                            in_else: false,
                        });
                    }
                    "else" => match frames.last_mut() {
                        Some(f) if !f.in_else => f.in_else = true,
                        _ => {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "%else inside an %ifdef block",
                                "unmatched or repeated %else",
                            );
                            recovering = true;
                        }
                    },
                    "endif" => {
                        if frames.pop().is_none() {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "%endif matching an %ifdef",
                                "unmatched %endif",
                            );
                            recovering = true;
                        }
                    }
                    other => {
                        self.err(
                            &display,
                            line,
                            code_trim,
                            "known % directive (%include/%define/%ifdef/%ifndef/%else/%endif)",
                            &format!("%{other}"),
                        );
                        recovering = true;
                    }
                }
                continue;
            }

            // --- section headers --------------------------------------------
            if is_sectionish {
                match self.try_section(code_trim, &display, line, conditional, depth) {
                    Ok(Some(new_ctx)) => {
                        *ctx = new_ctx;
                        continue;
                    }
                    Ok(None) => {
                        // Attribute-only bracket line: fall through to
                        // entry handling for the current section.
                    }
                    Err(()) => {
                        recovering = true;
                        continue;
                    }
                }
            }

            // --- assignments --------------------------------------------------
            let in_script = matches!(ctx, Ctx::Script(_));
            if !in_script {
                if let Some((name, value)) = assignment_of(code_trim) {
                    self.root.globals.push((name, value));
                    continue;
                }
            }

            // --- section content ---------------------------------------------
            match &ctx {
                Ctx::None => {
                    self.err(
                        &display,
                        line,
                        code_trim,
                        "section header, assignment, or directive",
                        "content before any section",
                    );
                    recovering = true;
                }
                Ctx::Image(idx) => {
                    let idx = *idx;
                    match extract_attributes(code_full) {
                        None => {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "closing ']' for attribute block",
                                "unterminated attribute block",
                            );
                            recovering = true;
                        }
                        Some((attrs, rest)) => {
                            let toks = tokenize(&rest);
                            let m = meta(conditional);
                            if toks.is_empty() {
                                if let Section::Image(s) = &mut self.root.sections[idx] {
                                    s.attribute_defaults.push(attrs);
                                }
                            } else {
                                let entry = FileEntry {
                                    target: toks[0].clone(),
                                    host: toks.get(1).cloned(),
                                    attrs,
                                    meta: m,
                                };
                                if let Section::Image(s) = &mut self.root.sections[idx] {
                                    s.entries.push(crate::abt::ImageEntry::File(entry));
                                }
                            }
                        }
                    }
                }
                Ctx::Script(idx) => {
                    let idx = *idx;
                    match extract_attributes(code_full) {
                        None => {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "closing ']' for attribute block",
                                "unterminated attribute block",
                            );
                            recovering = true;
                        }
                        Some((attrs, rest)) => {
                            let mut toks = tokenize(&rest);
                            let mut background = false;
                            if toks.last().map(|t| t == "&").unwrap_or(false) {
                                toks.pop();
                                background = true;
                            }
                            if !toks.is_empty() {
                                let exe = toks.remove(0);
                                let inv = ServiceInvocation {
                                    exe,
                                    args: toks,
                                    attrs,
                                    raw: code_trim.to_string(),
                                    background,
                                    meta: meta(conditional),
                                };
                                if let Section::Script(s) = &mut self.root.sections[idx] {
                                    s.invocations.push(inv);
                                }
                            }
                        }
                    }
                }
                Ctx::Defaults(idx) => {
                    let idx = *idx;
                    match extract_attributes(code_full) {
                        None => {
                            self.err(
                                &display,
                                line,
                                code_trim,
                                "closing ']' for attribute block",
                                "unterminated attribute block",
                            );
                            recovering = true;
                        }
                        Some((mut attrs, rest)) => {
                            let toks = tokenize(&rest);
                            if !toks.is_empty() {
                                merge_attrs(&mut attrs, parse_attr_tokens(&toks, code_trim));
                            }
                            if let Section::Defaults(s) = &mut self.root.sections[idx] {
                                merge_attrs(&mut s.attrs, attrs);
                            }
                        }
                    }
                }
                Ctx::Other(idx) => {
                    let idx = *idx;
                    if let Section::Other(s) = &mut self.root.sections[idx] {
                        s.line_count += 1;
                    }
                }
            }
        }

        if !frames.is_empty() {
            let last = lines.last();
            let (pline, lline, raw) = match last {
                Some(l) => (l.physical_start, l.logical_no, l.text.clone()),
                None => (0, 0, String::new()),
            };
            self.errors.push(ParseError {
                file: display.clone(),
                physical_line: pline,
                logical_line: lline,
                raw,
                expected: "%endif for each %ifdef/%ifndef".to_string(),
                found: format!("{} unclosed conditional(s) at end of file", frames.len()),
            });
        }
        stack.pop();
    }

    /// Try to interpret the line as a section header. `Ok(None)`
    /// means it is an attribute-only bracket line (caller falls
    /// through to entry handling); `Err(())` = parse error logged.
    fn try_section(
        &mut self,
        code: &str,
        display: &str,
        line: &LogicalLine,
        conditional: bool,
        depth: u32,
    ) -> Result<Option<Ctx>, ()> {
        let t = code.trim_start();
        debug_assert!(t.starts_with('['));
        let close = match t.find(']') {
            Some(c) => c,
            None => {
                self.err(
                    display,
                    line,
                    code,
                    "closing ']' for section header",
                    "unterminated '['",
                );
                return Err(());
            }
        };
        let content = &t[1..close];
        let rest = t[close + 1..].trim();
        let mut words = content.split_whitespace();
        let name = match words.next() {
            Some(n) => n,
            None => return Ok(None),
        };
        if name.contains('=') {
            return Ok(None); // attribute-only line
        }
        let header_rest: Vec<String> = words.map(str::to_string).collect();
        let known = matches!(
            name,
            "image" | "virtual" | "+script" | "+script_postload" | "+defaults"
        ) || name.starts_with("+module");
        let m = NodeMeta::new(
            display.to_string(),
            line.physical_start,
            line.logical_no,
            conditional,
            depth,
        );
        if known {
            let idx = self.root.sections.len();
            match name {
                "image" | "virtual" => {
                    let mut cpu = None;
                    if !header_rest.is_empty() {
                        let a = parse_attr_tokens(&header_rest, code);
                        cpu = a.cpu;
                    }
                    self.root.sections.push(Section::Image(ImageSection {
                        virtual_: name == "virtual",
                        cpu,
                        entries: Vec::new(),
                        attribute_defaults: Vec::new(),
                        meta: m,
                    }));
                    Ok(Some(Ctx::Image(idx)))
                }
                "+script" | "+script_postload" => {
                    self.root.sections.push(Section::Script(ScriptSection {
                        postload: name == "+script_postload",
                        invocations: Vec::new(),
                        meta: m,
                    }));
                    Ok(Some(Ctx::Script(idx)))
                }
                "+defaults" => {
                    self.root.sections.push(Section::Defaults(DefaultsSection {
                        attrs: AttributeSet::default(),
                        meta: m,
                    }));
                    Ok(Some(Ctx::Defaults(idx)))
                }
                _ => {
                    self.root.sections.push(Section::Other(OtherSection {
                        name: name.to_string(),
                        line_count: 0,
                        meta: m,
                    }));
                    Ok(Some(Ctx::Other(idx)))
                }
            }
        } else if rest.is_empty() && header_rest.is_empty() {
            // Unknown bare section name → OtherSection.
            let idx = self.root.sections.len();
            self.root.sections.push(Section::Other(OtherSection {
                name: name.to_string(),
                line_count: 0,
                meta: m,
            }));
            Ok(Some(Ctx::Other(idx)))
        } else {
            Ok(None)
        }
    }
}

/// Parse a buildfile at `path` (plus its %include tree).
/// `Err` only when the root file itself cannot be read.
pub fn parse_buildfile(path: &Path) -> Result<ParseOutcome, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read buildfile '{}': {e}", path.display()))?;
    let mut parser = Parser {
        root: BuildfileRoot::default(),
        errors: Vec::new(),
        include_chain: Vec::new(),
        seen_files: HashSet::new(),
        sources: HashMap::new(),
        logical_lines: 0,
        defines: HashSet::new(),
    };
    let mut stack = Vec::new();
    let mut ctx = Ctx::None;
    parser.parse_file(
        path,
        path.display().to_string(),
        text,
        0,
        &mut stack,
        &mut ctx,
        false,
    );
    Ok(ParseOutcome {
        root: parser.root,
        errors: parser.errors,
        include_chain: parser.include_chain,
        sources: parser.sources,
        logical_lines: parser.logical_lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abt::Section;
    use std::fs;

    fn parse_str(src: &str) -> ParseOutcome {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("test.buildfile");
        fs::write(&p, src).unwrap();
        // Sources are owned strings — safe after the tempdir drops.
        parse_buildfile(&p).unwrap()
    }

    #[test]
    fn parses_sections_entries_and_attributes() {
        let out = parse_str(
            "[image]\n\
             /usr/bin/mydaemon [uid=0 perms=0755 +abilities=io_net,net_config]\n\
             /etc/myconf.conf\n\
             [+script]\n\
             slogger2 -b 64k &\n\
             waitfor /dev/slog2\n\
             io-sock -d e1000\n",
        );
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.root.sections.len(), 2);
        let Section::Image(img) = &out.root.sections[0] else {
            panic!("first section is image");
        };
        assert_eq!(img.entries.len(), 2);
        let crate::abt::ImageEntry::File(f) = &img.entries[0] else {
            panic!("file entry");
        };
        assert_eq!(f.target, "/usr/bin/mydaemon");
        assert_eq!(f.attrs.uid, Some(0));
        assert_eq!(f.attrs.perms, Some(0o755));
        assert_eq!(f.attrs.abilities, vec!["io_net", "net_config"]);
        let Section::Script(script) = &out.root.sections[1] else {
            panic!("script section");
        };
        assert_eq!(script.invocations.len(), 3);
        assert_eq!(script.invocations[0].exe, "slogger2");
        assert!(script.invocations[0].background);
        assert!(script.invocations[1].is_waitfor());
    }

    #[test]
    fn continuations_and_comments() {
        let out = parse_str(
            "# leading comment\n\
             [image]\n\
             /usr/bin/tool \\\n\
               [uid=0] # trailing comment\n\
             [+script]\n\
             mycmd arg1 # comment with [brackets]\n",
        );
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let Section::Image(img) = &out.root.sections[0] else {
            panic!("image");
        };
        assert_eq!(img.entries.len(), 1);
        let crate::abt::ImageEntry::File(f) = &img.entries[0] else {
            panic!("file");
        };
        // Continuation joined: physical line is the first line.
        assert_eq!(f.meta.physical_line, 3);
        assert_eq!(f.attrs.uid, Some(0));
    }

    #[test]
    fn recovery_reports_multiple_errors() {
        let out = parse_str(
            "[uid=0\n\
             stray line before sections\n\
             [image]\n\
             /a/b [unterminated\n\
             \n\
             /c/d\n",
        );
        // Unterminated section header line + broken attribute line
        // both recorded; parsing resumes after blank line.
        assert!(out.errors.len() >= 2, "{:?}", out.errors);
        let Section::Image(img) = &out.root.sections[0] else {
            panic!("image section recovered");
        };
        // /c/d after the blank sync line made it in.
        assert!(
            img.entries.iter().any(|e| e.meta().physical_line == 6),
            "{:?}",
            img.entries
        );
    }

    #[test]
    fn conditional_both_branches_annotated() {
        let out = parse_str(
            "%define FEATURE_X\n\
             [image]\n\
             %ifdef FEATURE_X\n\
             /taken/path\n\
             %else\n\
             /nottaken/path\n\
             %endif\n\
             %ifndef FEATURE_X\n\
             /alsonottaken/path\n\
             %endif\n",
        );
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let Section::Image(img) = &out.root.sections[0] else {
            panic!("image");
        };
        let by_path: Vec<(&str, bool)> = img
            .entries
            .iter()
            .map(|e| {
                let crate::abt::ImageEntry::File(f) = e else {
                    panic!("file entry");
                };
                (f.target.as_str(), f.meta.conditional)
            })
            .collect();
        assert_eq!(
            by_path,
            vec![
                ("/taken/path", false),
                ("/nottaken/path", true),
                ("/alsonottaken/path", true)
            ]
        );
    }

    #[test]
    fn include_grafts_with_true_source_and_cycle_errors() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join("part.buildfile"),
            "[image]\n/included/path\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("cycle.buildfile"),
            "%include \"test.buildfile\"\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("test.buildfile"),
            "[image]\n/main/path\n%include \"part.buildfile\"\n%include \"cycle.buildfile\"\n",
        )
        .unwrap();
        let out = parse_buildfile(&tmp.path().join("test.buildfile")).unwrap();
        // Cycle recorded as parse error, no hang.
        assert!(
            out.errors.iter().any(|e| e.found.contains("circular")),
            "{:?}",
            out.errors
        );
        let all_files: Vec<String> = out
            .root
            .image_entries()
            .iter()
            .map(|e| e.meta().file.clone())
            .collect();
        assert!(
            all_files.iter().any(|f| f.ends_with("part.buildfile")),
            "{all_files:?}"
        );
        let entries = out.root.image_entries();
        let included = entries
            .iter()
            .find(|e| e.meta().file.ends_with("part.buildfile"))
            .unwrap();
        assert_eq!(included.meta().include_depth, 1);
        assert_eq!(out.include_chain.len(), 3);
    }

    #[test]
    fn assignments_and_unbalanced_conditionals() {
        let out = parse_str("MYVAR=value1\n[image]\n/a\n%endif\n");
        assert_eq!(out.root.globals.len(), 1);
        assert!(out.errors.iter().any(|e| e.found.contains("%endif")));

        let out2 = parse_str("[image]\n%ifdef NOPE\n/a\n");
        assert!(
            out2.errors.iter().any(|e| e.found.contains("unclosed")),
            "{:?}",
            out2.errors
        );
    }

    #[test]
    fn dod_synthetic_full_structure() {
        // DoD: all five section types, three %includes, one
        // %ifdef, three continuations -> clean parse, expected
        // ABT node counts, grafted nodes at true source lines.
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        fs::write(
            d.join("inc1.buildfile"),
            "[image]\n${QNX_TARGET}/usr/bin/random [perms=0755]\n",
        )
        .unwrap();
        fs::write(d.join("inc2.buildfile"), "pipe\nrandom2-svc\n").unwrap();
        fs::write(d.join("inc3.buildfile"), "[+script]\nextra-svc\n").unwrap();
        let main = "\
%define FROM_MAIN\n\
[image]\n\
${QNX_TARGET}/usr/bin/io-sock \\\n\
    [perms=0755 abilities=io_net,net_config,net_control]\n\
%include \"inc1.buildfile\"\n\
[virtual cpu=x86_64]\n\
${QNX_TARGET}/procnto-smp-instr\n\
[+script]\n\
slogger2 -b 64k \\\n\
&\n\
waitfor /dev/slog2\n\
%include \"inc2.buildfile\"\n\
[+script_postload]\n\
myapp --init \\\n\
    --verbose\n\
[+defaults]\n\
[perms=0644]\n\
%ifdef FROM_MAIN\n\
%include \"inc3.buildfile\"\n\
%endif\n";
        let main_path = d.join("main.buildfile");
        fs::write(&main_path, main).unwrap();
        let out = parse_buildfile(&main_path).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        // Sections: Image(main), Image(inc1), Virtual, Script,
        // ScriptPostload, Defaults, Script(inc3).
        assert_eq!(out.root.sections.len(), 7);
        // Image entries grafted from inc1 keep their true source.
        let entries = out.root.image_entries();
        assert_eq!(entries.len(), 3);
        let random = entries
            .iter()
            .find_map(|e| match e {
                crate::abt::ImageEntry::File(f) if f.target.contains("random") => Some(f),
                _ => None,
            })
            .unwrap();
        assert!(
            random.meta.file.ends_with("inc1.buildfile"),
            "{}",
            random.meta.file
        );
        assert_eq!(random.meta.physical_line, 2);
        // Script invocations: slogger2, waitfor, pipe, random2-svc
        // (inc2, same section), myapp (postload), extra-svc (inc3).
        let invocations = out.root.script_invocations(true);
        assert_eq!(invocations.len(), 6);
        let slogger2 = invocations.first().unwrap();
        assert_eq!(slogger2.meta.physical_line, 9);
        assert!(slogger2.background, "continuation-joined &");
        let extra = invocations.last().unwrap();
        assert!(extra.meta.file.ends_with("inc3.buildfile"));
        assert!(!extra.meta.conditional, "taken %ifdef branch");
    }

    #[test]
    fn dod_three_malformed_lines_recover() {
        // DoD: 3 malformed lines -> 3 parse errors; correctly
        // formed lines after sync points still produce nodes.
        let out = parse_str(
            "[image\n\
             ${QNX_TARGET}/usr/bin/io-sock [perms=0755]\n\
             %endif\n\
             [+script]\n\
             slogger &\n\
             %ifdef NEVER_DEFINED\n\
             pipe\n",
        );
        assert_eq!(out.errors.len(), 3, "{:?}", out.errors);
        let invocations = out.root.script_invocations(true);
        let names: Vec<&str> = invocations.iter().map(|i| i.exe.as_str()).collect();
        assert!(names.contains(&"slogger"), "{names:?}");
        assert!(names.contains(&"pipe"), "both branches parsed: {names:?}");
        assert!(invocations.last().unwrap().meta.conditional);
    }

    #[test]
    fn attribute_forms() {
        let (attrs, rest) =
            extract_attributes("/sbin/cmd [uid=0,gid=0 +setuid perms=0755]").unwrap();
        assert_eq!(attrs.uid, Some(0));
        assert_eq!(attrs.gid, Some(0));
        assert!(attrs.setuid);
        assert_eq!(attrs.perms, Some(0o755));
        assert!(rest.contains("/sbin/cmd"));
    }
}
