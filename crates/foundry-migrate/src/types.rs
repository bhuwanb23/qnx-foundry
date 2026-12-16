//! Shared data model for the migration scanner (§6.4 pattern
//! records, findings, file classes, guard contexts).
//!
//! The `Finding` shape anticipates the §6.8 JSON schema so the CI
//! renderer later is a thin serializer; §6.6 confidence modifiers
//! and §6.7 display rules build on `confidence` and
//! `guard_context` recorded here.

use serde::Serialize;

/// The ten migration categories (§6.3), in spec order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Category {
    /// Category 1: Networking Stack — io-pkt → io-sock.
    Net,
    /// Category 2: Interrupt API Changes.
    Interrupt,
    /// Category 3: QNET Removal.
    Qnet,
    /// Category 4: Removed Utilities & Services.
    Utilities,
    /// Category 5: Library ABI Changes.
    Libc,
    /// Category 6: Process Manager Changes.
    Procnto,
    /// Category 7: Logging — slogger1 → slogger2.
    Logging,
    /// Category 8: Legacy Audio Subsystem.
    Audio,
    /// Category 9: Driver Model Changes.
    Drivers,
    /// Category 10: Miscellaneous Changed APIs.
    Misc,
}

impl Category {
    /// All ten categories in spec order (checklist order is a
    /// separate §6.7 concern).
    pub const ALL: [Category; 10] = [
        Category::Net,
        Category::Interrupt,
        Category::Qnet,
        Category::Utilities,
        Category::Libc,
        Category::Procnto,
        Category::Logging,
        Category::Audio,
        Category::Drivers,
        Category::Misc,
    ];

    /// Short code used in pattern IDs (`NET`, `INT`, …).
    pub fn code(self) -> &'static str {
        match self {
            Category::Net => "NET",
            Category::Interrupt => "INT",
            Category::Qnet => "QNET",
            Category::Utilities => "UTIL",
            Category::Libc => "LIBC",
            Category::Procnto => "PROC",
            Category::Logging => "LOG",
            Category::Audio => "AUD",
            Category::Drivers => "DRV",
            Category::Misc => "MISC",
        }
    }

    /// Human-facing category name (§6.0 `--category` values are the
    /// lowercase CLI names in [`Category::cli_name`]).
    pub fn display_name(self) -> &'static str {
        match self {
            Category::Net => "Networking (io-pkt→io-sock)",
            Category::Interrupt => "Interrupt API",
            Category::Qnet => "QNET Removal",
            Category::Utilities => "Removed Utilities & Services",
            Category::Libc => "Library ABI Changes",
            Category::Procnto => "Process Manager",
            Category::Logging => "Logging (slogger1→slogger2)",
            Category::Audio => "Legacy Audio",
            Category::Drivers => "Driver Model",
            Category::Misc => "Miscellaneous APIs",
        }
    }

    /// Lowercase CLI name accepted by `--category` (§6.0).
    pub fn cli_name(self) -> &'static str {
        match self {
            Category::Net => "network",
            Category::Interrupt => "interrupt",
            Category::Qnet => "qnet",
            Category::Utilities => "utilities",
            Category::Libc => "libc",
            Category::Procnto => "procnto",
            Category::Logging => "logging",
            Category::Audio => "audio",
            Category::Drivers => "drivers",
            Category::Misc => "misc",
        }
    }

    /// Parses a §6.0 `--category` CLI name.
    pub fn from_cli_name(name: &str) -> Option<Category> {
        Category::ALL
            .into_iter()
            .find(|c| c.cli_name() == name.to_ascii_lowercase())
    }
}

/// Finding severity (§6.3/§6.4). Ordering: Breaking > Warning > Info.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Severity {
    /// 🔴 Will not build/run on QNX 8.0.
    Breaking,
    /// 🟡 Compiles but behaves incorrectly at runtime.
    Warning,
    /// 🟢 Advisory only.
    Info,
}

impl Severity {
    /// Numeric rank for comparisons and effort scoring input.
    pub fn rank(self) -> u8 {
        match self {
            Severity::Breaking => 3,
            Severity::Warning => 2,
            Severity::Info => 1,
        }
    }

    /// Uppercase schema name (§6.8 JSON).
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Breaking => "BREAKING",
            Severity::Warning => "WARNING",
            Severity::Info => "INFO",
        }
    }

    /// Display label with the §6.7 emoji.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Breaking => "🔴 BREAKING",
            Severity::Warning => "🟡 WARNING",
            Severity::Info => "🟢 INFO",
        }
    }
}

/// §6.7 effort score: `(BREAKING × 5) + (WARNING × 2)`; INFO
/// contributes 0.
pub fn effort_score(breaking: u32, warning: u32) -> u32 {
    breaking * 5 + warning * 2
}

/// Effort band (§6.7 Section 1): score 0 → CLEAN, 1–10 MINOR,
/// 11–50 MODERATE, 51–150 SIGNIFICANT, 151+ MAJOR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum EffortBand {
    Clean,
    Minor,
    Moderate,
    Significant,
    Major,
}

impl EffortBand {
    /// Band for an effort score (§6.7 thresholds).
    pub fn from_score(score: u32) -> EffortBand {
        match score {
            0 => EffortBand::Clean,
            1..=10 => EffortBand::Minor,
            11..=50 => EffortBand::Moderate,
            51..=150 => EffortBand::Significant,
            _ => EffortBand::Major,
        }
    }

    /// Uppercase schema name (§6.8 JSON).
    pub fn as_str(self) -> &'static str {
        match self {
            EffortBand::Clean => "CLEAN",
            EffortBand::Minor => "MINOR",
            EffortBand::Moderate => "MODERATE",
            EffortBand::Significant => "SIGNIFICANT",
            EffortBand::Major => "MAJOR",
        }
    }

    /// Display label with the §6.7 work-estimate parenthetical.
    pub fn label(self) -> &'static str {
        match self {
            EffortBand::Clean => "CLEAN",
            EffortBand::Minor => "MINOR (hours of work)",
            EffortBand::Moderate => "MODERATE (days of work)",
            EffortBand::Significant => {
                "SIGNIFICANT (weeks of work — consider a phased migration plan)"
            }
            EffortBand::Major => "MAJOR (architectural review recommended before beginning)",
        }
    }
}

/// Report verdict (§6.7 Section 1 / §6.8 schema).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Verdict {
    MigrationRequired,
    WarningsPresent,
    ReviewRecommended,
    Clean,
}

impl Verdict {
    /// Verdict for a finding-count triple (§6.7).
    pub fn from_counts(breaking: u32, warning: u32, info: u32) -> Verdict {
        if breaking > 0 {
            Verdict::MigrationRequired
        } else if warning > 0 {
            Verdict::WarningsPresent
        } else if info > 0 {
            Verdict::ReviewRecommended
        } else {
            Verdict::Clean
        }
    }

    /// Uppercase schema name (§6.8 JSON).
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::MigrationRequired => "MIGRATION_REQUIRED",
            Verdict::WarningsPresent => "WARNINGS_PRESENT",
            Verdict::ReviewRecommended => "REVIEW_RECOMMENDED",
            Verdict::Clean => "CLEAN",
        }
    }

    /// Display label with the §6.7 emoji.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::MigrationRequired => "🔴 MIGRATION REQUIRED",
            Verdict::WarningsPresent => "🟡 WARNINGS PRESENT",
            Verdict::ReviewRecommended => "🟢 REVIEW RECOMMENDED",
            Verdict::Clean => "✅ CLEAN",
        }
    }
}

/// Confidence in a finding (§6.4 base values; §6.6 runtime
/// modifiers shift the displayed value — see `modifiers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Confidence {
    High,
    MediumHigh,
    Medium,
    Low,
    VeryLow,
}

impl Confidence {
    /// Uppercase schema name (§6.8 JSON).
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::High => "HIGH",
            Confidence::MediumHigh => "MEDIUM_HIGH",
            Confidence::Medium => "MEDIUM",
            Confidence::Low => "LOW",
            Confidence::VeryLow => "VERY_LOW",
        }
    }

    /// Shift by `delta` levels (+1 = one step toward HIGH,
    /// −1 = one step toward VERY_LOW), clamped to the scale.
    /// Used by the §6.6 guard-context modifiers.
    pub fn shifted(self, delta: i32) -> Confidence {
        const ORDER: [Confidence; 5] = [
            Confidence::VeryLow,
            Confidence::Low,
            Confidence::Medium,
            Confidence::MediumHigh,
            Confidence::High,
        ];
        let idx = ORDER.iter().position(|c| *c == self).unwrap_or(2) as i32;
        ORDER[(idx + delta).clamp(0, ORDER.len() as i32 - 1) as usize]
    }
}

/// Which engine(s) a pattern runs on (§6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// Regex scanner only.
    A,
    /// AST scanner only.
    B,
    /// Both engines (findings merged/deduped in §6.5).
    AB,
}

/// Concrete engine that produced a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Engine {
    /// Regex pattern scanner.
    A,
    /// AST (pure-Rust AST-lite) scanner.
    B,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Engine::A => "A",
            Engine::B => "B",
        }
    }
}

/// Match scope for Engine A patterns (§6.2/§6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchScope {
    /// Whole file text (no region restriction).
    FullFile,
    /// Only matches whose start lies in a code region.
    CodeRegion,
    /// Only matches inside string literals.
    StringLiteral,
    /// Only matches inside comments.
    CommentRegion,
    /// Any region.
    Any,
}

/// The five file categories from §6.1 discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum FileClass {
    /// `.c/.cpp/.cc/.cxx/.C` — both engines.
    Source,
    /// `.h/.hpp/.hh/.H` — both engines.
    Header,
    /// CMake/Make/Meson/Autotools files — Engine A, build pattern set.
    BuildSystem,
    /// QNX buildfiles (`.buildfile`, `.ifs`, `[image]`/`[virtual]`) — Engine A.
    QnxBuildfile,
    /// Scripts/config — Engine A, low-confidence patterns.
    Script,
}

impl FileClass {
    pub const ALL: [FileClass; 5] = [
        FileClass::Source,
        FileClass::Header,
        FileClass::BuildSystem,
        FileClass::QnxBuildfile,
        FileClass::Script,
    ];

    /// Short label for stats tables.
    pub fn label(self) -> &'static str {
        match self {
            FileClass::Source => "source",
            FileClass::Header => "header",
            FileClass::BuildSystem => "build system",
            FileClass::QnxBuildfile => "QNX buildfile",
            FileClass::Script => "script/config",
        }
    }

    /// Whether Engine B (AST) processes this class.
    pub fn ast_eligible(self) -> bool {
        matches!(self, FileClass::Source | FileClass::Header)
    }
}

/// Preprocessor guard context of a finding's line (§6.2 guard map;
/// consumed by §6.6 modifiers later).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum GuardContext {
    /// No relevant guard.
    None,
    /// Inside `#ifdef __QNX__` / `#if defined(__QNX__)`.
    IfdefQnx,
    /// Inside `#ifndef __QNX__`.
    IfndefQnx,
    /// Inside a `__linux__` guard.
    IfLinux,
    /// Inside `#if 0`.
    IfZero,
    /// Inside a `__QNX_MAJOR__`/`__QNX_MINOR__` version conditional.
    VersionConditional,
}

impl GuardContext {
    /// Uppercase schema-style name.
    pub fn as_str(self) -> &'static str {
        match self {
            GuardContext::None => "NONE",
            GuardContext::IfdefQnx => "IFDEF_QNX",
            GuardContext::IfndefQnx => "IFNDEF_QNX",
            GuardContext::IfLinux => "IF_LINUX",
            GuardContext::IfZero => "IF_ZERO",
            GuardContext::VersionConditional => "VERSION_CONDITIONAL",
        }
    }
}

/// How an Engine B pattern queries the token stream. The pure-Rust
/// AST-lite engine (§6.2 deviation) interprets these; a future
/// tree-sitter engine maps them to concrete queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AstQuery {
    /// Function call with exactly this name: `name(`.
    CallExact(&'static str),
    /// Function call with any of these exact names.
    CallAnyOf(&'static [&'static str]),
    /// Function call whose identifier starts with this prefix.
    CallPrefix(&'static str),
    /// Function call whose identifier starts with any of these prefixes.
    CallPrefixAnyOf(&'static [&'static str]),
    /// Call `call(` whose argument tokens include `arg`.
    CallArgToken(&'static str, &'static str),
    /// `#include` whose path contains this marker fragment.
    IncludeContains(&'static str),
    /// `#include` whose path contains any of these marker fragments.
    IncludeAnyOf(&'static [&'static str]),
    /// Any identifier token equal to this name.
    Identifier(&'static str),
    /// Any identifier token equal to one of these names.
    IdentifierAnyOf(&'static [&'static str]),
    /// Any identifier token starting with this prefix.
    IdentifierPrefix(&'static str),
    /// Macro invocation `NAME(` (object/function-like macro use).
    Macro(&'static str),
    /// `dlopen(` whose first string argument names a versioned libc.
    DlopenVersionedLibc,
    /// `mmap(` call containing `MAP_NOSYNC` or `MAP_LAZY` in its arguments.
    MmapLegacyFlags,
    /// `ThreadCtl(_NTO_TCTL_RUNMASK, <literal mask>)` with a small literal.
    ThreadCtlRunmaskLiteral,
    /// `sysconf(_SC_NPROCESSORS_ONLN) == 1` comparison.
    SysconfOnlnEqualsOne,
    /// `__LIBC_MINOR__` compared with a value ≤ 5 in a preprocessor conditional.
    LibcMinorCompare,
}

/// One pattern-database record (§6.4).
#[derive(Debug, Clone)]
pub struct Pattern {
    /// Stable ID, e.g. `MIGRATE-NET-001`. Never reused (§6.4).
    pub id: &'static str,
    /// Category-local number (001, 002, …) for dedup tie-breaks.
    pub num: u16,
    /// Owning category.
    pub category: Category,
    /// Engine(s) this pattern runs on.
    pub engine: EngineKind,
    /// Engine A regex (when engine includes A).
    pub regex: Option<&'static str>,
    /// Engine B query descriptor (when engine includes B).
    pub ast_query: Option<AstQuery>,
    /// Engine A match scope.
    pub scope: MatchScope,
    /// File classes this pattern applies to.
    pub file_categories: &'static [FileClass],
    /// Optional context-confirmation regex (Engine A): must also
    /// match within `radius` lines of the primary match.
    pub context_confirmation: Option<(&'static str, usize)>,
    /// Severity assigned at authoring time.
    pub severity: Severity,
    /// Base confidence (§6.4); §6.6 modifiers apply at runtime later.
    pub base_confidence: Confidence,
    /// One-sentence description of what is detected.
    pub short_description: &'static str,
    /// One sentence: what breaks if not fixed.
    pub impact_statement: &'static str,
    /// Concrete migration path (report suggestion / `--fix-hints`).
    pub replacement_strategy: &'static str,
    /// Illustrative triggering fragment (fix-hints content).
    pub before_example: &'static str,
    /// Corrected equivalent (fix-hints content).
    pub after_example: &'static str,
    /// Deprecated patterns are suppressed at runtime (§6.4).
    pub deprecated_since: Option<&'static str>,
}

/// One deduplicated finding (post §6.5), ready for rendering.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    /// Pattern ID (`MIGRATE-...`).
    pub pattern_id: String,
    /// Owning category.
    pub category: Category,
    /// Severity.
    pub severity: Severity,
    /// Confidence after §6.6 modifiers (base confidence when no
    /// guard modifier applies).
    pub confidence: Confidence,
    /// Engine that produced the retained finding.
    pub engine: Engine,
    /// Scan-root-relative file path (`/` separators).
    pub file: String,
    /// 1-indexed start line.
    pub line: u32,
    /// 1-indexed start column.
    pub col: u32,
    /// Matched source text (trimmed).
    pub matched_text: String,
    /// Engine B node-kind label, when applicable.
    pub node_kind: Option<String>,
    /// Preprocessor guard context at the finding site.
    pub guard_context: GuardContext,
    /// Pattern IDs absorbed at this location during dedup (§6.5).
    pub co_located_patterns: Vec<String>,
    /// Transitive includer count for header findings (§6.5 step 3);
    /// 0 for non-header findings.
    pub header_cascade_count: usize,
    /// §6.6: finding sits in a version-conditional guard
    /// (`__QNX_MAJOR__`/`__QNX_MINOR__`) — display as
    /// REVIEW REQUIRED; confidence itself is unchanged.
    pub review_required: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_codes_and_cli_names_roundtrip() {
        assert_eq!(Category::ALL.len(), 10);
        for cat in Category::ALL {
            assert_eq!(Category::from_cli_name(cat.cli_name()), Some(cat));
            assert!(!cat.code().is_empty());
        }
        assert_eq!(Category::from_cli_name("bogus"), None);
        assert_eq!(Category::from_cli_name("NETWORK"), Some(Category::Net));
    }

    #[test]
    fn severity_ranking() {
        assert!(Severity::Breaking.rank() > Severity::Warning.rank());
        assert!(Severity::Warning.rank() > Severity::Info.rank());
    }
}
