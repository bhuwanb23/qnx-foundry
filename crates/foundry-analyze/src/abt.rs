//! Abstract Buildfile Tree (§7.1.1): the structured in-memory
//! representation produced by the parser. Every node carries its
//! true source location (included files report their own file and
//! physical line), logical line number, include depth, and whether
//! it sits in a non-taken conditional branch.

use std::path::PathBuf;

/// Lint severity (§7.1.2 rule database). Distinct from
/// foundry-migrate's BREAKING/WARNING/INFO tiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LintSeverity {
    Info = 1,
    Warning = 2,
    Error = 3,
}

impl LintSeverity {
    pub fn rank(self) -> u8 {
        self as u8
    }
    /// Uppercase schema name.
    pub fn as_str(self) -> &'static str {
        match self {
            LintSeverity::Error => "ERROR",
            LintSeverity::Warning => "WARNING",
            LintSeverity::Info => "INFO",
        }
    }
    /// Display label with severity emoji.
    pub fn label(self) -> &'static str {
        match self {
            LintSeverity::Error => "🔴 ERROR",
            LintSeverity::Warning => "🟡 WARNING",
            LintSeverity::Info => "🟢 INFO",
        }
    }
    /// Parse a §7.0 `--severity` value (`error|warning|info|all`).
    pub fn from_cli(s: &str) -> Option<Option<LintSeverity>> {
        match s.to_ascii_lowercase().as_str() {
            "all" => Some(None),
            "error" => Some(Some(LintSeverity::Error)),
            "warning" => Some(Some(LintSeverity::Warning)),
            "info" => Some(Some(LintSeverity::Info)),
            _ => None,
        }
    }
}

/// Common per-node source location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeMeta {
    /// Display path of the file the node was parsed from (the
    /// included file itself for grafted nodes, not the %include
    /// site).
    pub file: String,
    /// 1-indexed physical line in that file (editor-visible).
    pub physical_line: u32,
    /// 1-indexed logical line (continuations joined) in that file.
    pub logical_line: u32,
    /// True when inside a conditional branch that %define
    /// evaluation says is not taken at build time.
    pub conditional: bool,
    /// Include depth: 0 for the root buildfile, +1 per %include.
    pub include_depth: u32,
}

impl NodeMeta {
    pub fn new(
        file: String,
        physical_line: u32,
        logical_line: u32,
        conditional: bool,
        include_depth: u32,
    ) -> Self {
        NodeMeta {
            file,
            physical_line,
            logical_line,
            conditional,
            include_depth,
        }
    }
}

/// Parsed `[attr=value, +flag]` attribute block (§7.1.1).
/// Unknown keys are preserved in `raw` but otherwise ignored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AttributeSet {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    /// Permission bits as an octal value (e.g. `0755` → 0o755).
    pub perms: Option<u32>,
    /// `type=` value (`executable`/`data`/`link` in spec terms).
    pub type_: Option<String>,
    /// Declared ability names, as written (case preserved).
    pub abilities: Vec<String>,
    pub priority: Option<i32>,
    pub scheduler: Option<String>,
    /// `cpu=` value (string form kept: `0`, `0-3`, `x86_64`...).
    pub cpu: Option<String>,
    pub optional: bool,
    pub followlink: bool,
    /// `+setuid` flag or `setuid` key present.
    pub setuid: bool,
    /// The full raw block text (for snippets/debugging).
    pub raw: String,
}

impl AttributeSet {
    pub fn is_empty(&self) -> bool {
        self.uid.is_none()
            && self.gid.is_none()
            && self.perms.is_none()
            && self.type_.is_none()
            && self.abilities.is_empty()
            && self.priority.is_none()
            && self.scheduler.is_none()
            && self.cpu.is_none()
            && !self.optional
            && !self.followlink
            && !self.setuid
    }

    /// Declared abilities, matched case-insensitively.
    pub fn declares(&self, ability: &str) -> bool {
        self.abilities
            .iter()
            .any(|a| a.eq_ignore_ascii_case(ability))
    }

    /// Runs as root: explicit `uid=0` or `+setuid`.
    pub fn runs_as_root(&self) -> bool {
        self.uid == Some(0) || self.setuid
    }
}

/// One host→target file mapping in an `[image]`/`[virtual]` section.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    /// Target (in-image) path — first token.
    pub target: String,
    /// Host path — second token when present, else `None`
    /// (defaults to the target path at image build time).
    pub host: Option<String>,
    pub attrs: AttributeSet,
    pub meta: NodeMeta,
}

impl FileEntry {
    /// Effective host path used for existence checks.
    pub fn effective_host(&self) -> &str {
        self.host.as_deref().unwrap_or(&self.target)
    }
    /// Basename of the target path (`/`-separated).
    pub fn target_basename(&self) -> &str {
        self.target.rsplit('/').next().unwrap_or(&self.target)
    }
    /// Basename of the effective host path.
    pub fn host_basename(&self) -> &str {
        let h = self.effective_host();
        h.rsplit('/').next().unwrap_or(h)
    }
}

/// One startup command line in a `+script`/`+script_postload`
/// section. `waitfor` lines are invocations too (exe = `waitfor`).
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceInvocation {
    /// Executable path as written (first token).
    pub exe: String,
    pub args: Vec<String>,
    pub attrs: AttributeSet,
    /// Raw logical line text (comment stripped).
    pub raw: String,
    /// Trailing `&` (background launch) present.
    pub background: bool,
    pub meta: NodeMeta,
}

impl ServiceInvocation {
    /// Basename of the executable path.
    pub fn basename(&self) -> &str {
        self.exe.rsplit('/').next().unwrap_or(&self.exe)
    }
    /// Is this a `waitfor` synchronization line?
    pub fn is_waitfor(&self) -> bool {
        self.basename() == "waitfor"
    }
}

/// Entries inside `[image]` / `[virtual]` sections.
#[derive(Debug, Clone, PartialEq)]
pub enum ImageEntry {
    File(FileEntry),
    /// Executable-style entry (line whose first token looks like a
    /// command and which carries no second path token). Parsed for
    /// completeness; rules mostly treat these like invocations.
    Exec(ServiceInvocation),
}

impl ImageEntry {
    pub fn meta(&self) -> &NodeMeta {
        match self {
            ImageEntry::File(f) => &f.meta,
            ImageEntry::Exec(e) => &e.meta,
        }
    }
    pub fn attrs(&self) -> &AttributeSet {
        match self {
            ImageEntry::File(f) => &f.attrs,
            ImageEntry::Exec(e) => &e.attrs,
        }
    }
    /// Basename used for DB lookups / name matching.
    pub fn basename(&self) -> &str {
        match self {
            ImageEntry::File(f) => f.target_basename(),
            ImageEntry::Exec(e) => e.basename(),
        }
    }
}

/// `[image]` or `[virtual ...]` section.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageSection {
    /// True for `[virtual]`, false for `[image]`.
    pub virtual_: bool,
    /// `cpu=` from the section header, when present.
    pub cpu: Option<String>,
    pub entries: Vec<ImageEntry>,
    /// Inline attribute blocks at section scope (`[uid=0]` lines
    /// applying to subsequent entries as defaults).
    pub attribute_defaults: Vec<AttributeSet>,
    pub meta: NodeMeta,
}

/// `+script` or `+script_postload` section.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptSection {
    /// True for `+script_postload`.
    pub postload: bool,
    pub invocations: Vec<ServiceInvocation>,
    pub meta: NodeMeta,
}

/// `+defaults` section: attribute defaults for subsequent entries.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultsSection {
    pub attrs: AttributeSet,
    pub meta: NodeMeta,
}

/// Any other section (`+module`, user-defined, ...). Content is
/// retained only as a line count; no rules target these.
#[derive(Debug, Clone, PartialEq)]
pub struct OtherSection {
    pub name: String,
    pub line_count: usize,
    pub meta: NodeMeta,
}

/// One ABT section.
#[derive(Debug, Clone, PartialEq)]
pub enum Section {
    Image(ImageSection),
    Script(ScriptSection),
    Defaults(DefaultsSection),
    Other(OtherSection),
}

impl Section {
    pub fn meta(&self) -> &NodeMeta {
        match self {
            Section::Image(s) => &s.meta,
            Section::Script(s) => &s.meta,
            Section::Defaults(s) => &s.meta,
            Section::Other(s) => &s.meta,
        }
    }
    /// Section display name (e.g. `image`, `+script`).
    pub fn name(&self) -> &str {
        match self {
            Section::Image(s) => {
                if s.virtual_ {
                    "virtual"
                } else {
                    "image"
                }
            }
            Section::Script(s) => {
                if s.postload {
                    "+script_postload"
                } else {
                    "+script"
                }
            }
            Section::Defaults(_) => "+defaults",
            Section::Other(s) => &s.name,
        }
    }
}

/// The Abstract Buildfile Tree root (§7.1.1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuildfileRoot {
    /// Sections in file order (includes grafted at %include sites).
    pub sections: Vec<Section>,
    /// Global `NAME=VALUE` assignments, in order.
    pub globals: Vec<(String, String)>,
}

impl BuildfileRoot {
    /// All `+script` invocations in ABT order (script sections in
    /// file order; postload included when `include_postload`).
    pub fn script_invocations(&self, include_postload: bool) -> Vec<&ServiceInvocation> {
        let mut out = Vec::new();
        for section in &self.sections {
            if let Section::Script(s) = section {
                if include_postload || !s.postload {
                    out.extend(s.invocations.iter());
                }
            }
        }
        out
    }

    /// All image-section entries in ABT order.
    pub fn image_entries(&self) -> Vec<&ImageEntry> {
        let mut out = Vec::new();
        for section in &self.sections {
            if let Section::Image(s) = section {
                out.extend(s.entries.iter());
            }
        }
        out
    }

    /// Every executable-ish node in ABT order (script invocations
    /// plus image exec entries), for rules that scan both.
    pub fn all_invocations(&self) -> Vec<&ServiceInvocation> {
        let mut out: Vec<&ServiceInvocation> = self.script_invocations(true);
        for section in &self.sections {
            if let Section::Image(s) = section {
                for entry in &s.entries {
                    if let ImageEntry::Exec(e) = entry {
                        out.push(e);
                    }
                }
            }
        }
        out
    }
}

/// A parser error with panic-mode recovery (§7.1.1). Surfaced in
/// the report as an ERROR finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub file: String,
    pub physical_line: u32,
    pub logical_line: u32,
    /// Raw logical line text.
    pub raw: String,
    /// What the parser expected.
    pub expected: String,
    /// What it found instead.
    pub found: String,
}

/// Outcome of parsing a buildfile (root file + include tree).
#[derive(Debug, Clone)]
pub struct ParseOutcome {
    pub root: BuildfileRoot,
    pub errors: Vec<ParseError>,
    /// Every file parsed, in first-seen order (root first),
    /// display paths — the §7.1.5 "include chain".
    pub include_chain: Vec<PathBuf>,
    /// Source text per display path (context windows).
    pub sources: std::collections::HashMap<String, String>,
    /// Total logical lines parsed across all files.
    pub logical_lines: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_ordering_and_cli_parse() {
        assert!(LintSeverity::Error > LintSeverity::Warning);
        assert!(LintSeverity::Warning > LintSeverity::Info);
        assert_eq!(
            LintSeverity::from_cli("error"),
            Some(Some(LintSeverity::Error))
        );
        assert_eq!(LintSeverity::from_cli("all"), Some(None));
        assert_eq!(LintSeverity::from_cli("bogus"), None);
    }

    #[test]
    fn attribute_set_declares_case_insensitive() {
        let attrs = AttributeSet {
            abilities: vec!["IO_NET".into(), "net_config".into()],
            ..Default::default()
        };
        assert!(attrs.declares("io_net"));
        assert!(attrs.declares("NET_CONFIG"));
        assert!(!attrs.declares("slog2_write"));
    }
}
