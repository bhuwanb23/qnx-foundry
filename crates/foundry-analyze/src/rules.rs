//! §7.1.2 rule database + §7.1.3 finding records.
//!
//! 35 rules in five categories (DEP deprecated components, SEC
//! ability security, SVC required services, STR structure,
//! BP best practices), transcribed from the spec with exact
//! severities. Execution (category order + dedup) lives in
//! `engine`.

use std::path::{Path, PathBuf};

use crate::abt::{
    AttributeSet, BuildfileRoot, FileEntry, ImageEntry, LintSeverity, NodeMeta, Section,
    ServiceInvocation,
};
use crate::capabilities::CapabilitiesDb;

/// Which services profile to enforce (§7.0 `--services-profile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicesProfile {
    /// Hard requirements only (slogger2, random).
    Minimal,
    /// Adds pipe + proc expectations (default).
    Standard,
    /// Adds all commonly-expected services.
    Full,
}

impl ServicesProfile {
    pub fn parse(s: &str) -> Option<ServicesProfile> {
        match s.to_ascii_lowercase().as_str() {
            "minimal" => Some(ServicesProfile::Minimal),
            "standard" => Some(ServicesProfile::Standard),
            "full" => Some(ServicesProfile::Full),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            ServicesProfile::Minimal => "minimal",
            ServicesProfile::Standard => "standard",
            ServicesProfile::Full => "full",
        }
    }
}

/// Rule category (§7.1.2 A–E), execution order DEP→SEC→SVC→STR→BP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleCategory {
    Dep,
    Sec,
    Svc,
    Str,
    Bp,
}

impl RuleCategory {
    pub const ALL: [RuleCategory; 5] = [
        RuleCategory::Dep,
        RuleCategory::Sec,
        RuleCategory::Svc,
        RuleCategory::Str,
        RuleCategory::Bp,
    ];
    pub fn code(self) -> &'static str {
        match self {
            RuleCategory::Dep => "DEP",
            RuleCategory::Sec => "SEC",
            RuleCategory::Svc => "SVC",
            RuleCategory::Str => "STR",
            RuleCategory::Bp => "BP",
        }
    }
    pub fn display_name(self) -> &'static str {
        match self {
            RuleCategory::Dep => "Deprecated and Removed Components",
            RuleCategory::Sec => "Security — Ability Declarations",
            RuleCategory::Svc => "Required System Services",
            RuleCategory::Str => "Structural and Ordering Issues",
            RuleCategory::Bp => "Best Practices and QNX 8.0 Idioms",
        }
    }
    /// One-line contextual header (§7.1.5 Section 3).
    pub fn context(self) -> &'static str {
        match self {
            RuleCategory::Dep => {
                "Components removed or deprecated in SDP 8.0 — these references will break the image build or boot."
            }
            RuleCategory::Sec => {
                "SDP 8.0's ability model: undeclared capabilities fail silently at runtime with EPERM — declare them in the buildfile."
            }
            RuleCategory::Svc => {
                "Missing or mis-ordered startup services degrade or break the booted system in hard-to-diagnose ways."
            }
            RuleCategory::Str => {
                "Structural problems in the buildfile itself — ordering, paths, and includes."
            }
            RuleCategory::Bp => {
                "QNX 8.0 idioms that are not errors today but prevent production-image problems."
            }
        }
    }
}

/// All 35 rule IDs (CLI `--rule` validation + tests).
pub const ALL_RULE_IDS: &[&str] = &[
    "BF-DEP-001",
    "BF-DEP-002",
    "BF-DEP-003",
    "BF-DEP-004",
    "BF-DEP-005",
    "BF-DEP-006",
    "BF-DEP-007",
    "BF-DEP-008",
    "BF-DEP-009",
    "BF-DEP-010",
    "BF-SEC-001",
    "BF-SEC-002",
    "BF-SEC-003",
    "BF-SEC-004",
    "BF-SEC-005",
    "BF-SEC-006",
    "BF-SVC-001",
    "BF-SVC-002",
    "BF-SVC-003",
    "BF-SVC-004",
    "BF-SVC-005",
    "BF-SVC-006",
    "BF-SVC-007",
    "BF-SVC-008",
    "BF-STR-001",
    "BF-STR-002",
    "BF-STR-003",
    "BF-STR-004",
    "BF-STR-005",
    "BF-STR-006",
    "BF-BP-001",
    "BF-BP-002",
    "BF-BP-003",
    "BF-BP-004",
    "BF-BP-005",
];

/// Category of a rule ID (prefix-based).
pub fn category_of(rule_id: &str) -> RuleCategory {
    match rule_id {
        r if r.starts_with("BF-DEP") => RuleCategory::Dep,
        r if r.starts_with("BF-SEC") => RuleCategory::Sec,
        r if r.starts_with("BF-SVC") => RuleCategory::Svc,
        r if r.starts_with("BF-STR") => RuleCategory::Str,
        _ => RuleCategory::Bp,
    }
}

/// A single lint finding (§7.1.3 record).
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub rule_id: &'static str,
    pub severity: LintSeverity,
    pub file: String,
    pub physical_line: u32,
    pub logical_line: u32,
    /// ABT node kind that triggered the rule.
    pub node_kind: &'static str,
    pub matched_text: String,
    pub description: String,
    pub impact: String,
    pub suggestion: String,
    /// Corrected line/attribute block (`--fix-hints`).
    pub fix_snippet: Option<String>,
    /// Stamp from a non-taken conditional branch.
    pub conditional: bool,
}

impl Finding {
    pub fn category(&self) -> RuleCategory {
        category_of(self.rule_id)
    }
}

/// Inputs beyond the ABT that rules need.
#[derive(Debug, Clone)]
pub struct RuleContext {
    pub profile: ServicesProfile,
    /// Detected target arch (`--arch`), for BF-STR-004.
    pub arch: Option<String>,
    /// `QNX_TARGET` env resolution, for BF-STR-003.
    pub qnx_target: Option<PathBuf>,
    /// Root buildfile display path (for whole-image findings).
    pub root_file: String,
}

impl RuleContext {
    pub fn new(profile: ServicesProfile, root_file: String) -> Self {
        RuleContext {
            profile,
            arch: None,
            qnx_target: std::env::var_os("QNX_TARGET")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            root_file,
        }
    }
    fn root_meta(&self) -> NodeMeta {
        NodeMeta::new(self.root_file.clone(), 1, 1, false, 0)
    }
}

// Central finding constructor used by all 35 rules; the flat
// parameter list keeps call sites readable.
#[allow(clippy::too_many_arguments)]
fn mk(
    rule_id: &'static str,
    severity: LintSeverity,
    meta: &NodeMeta,
    node_kind: &'static str,
    matched: impl Into<String>,
    description: impl Into<String>,
    impact: impl Into<String>,
    suggestion: impl Into<String>,
    fix_snippet: Option<String>,
) -> Finding {
    Finding {
        rule_id,
        severity,
        file: meta.file.clone(),
        physical_line: meta.physical_line,
        logical_line: meta.logical_line,
        node_kind,
        matched_text: matched.into(),
        description: description.into(),
        impact: impact.into(),
        suggestion: suggestion.into(),
        fix_snippet,
        conditional: meta.conditional,
    }
}

/// A unified executable view (file entry merged with same-basename
/// script invocation) used by SEC and BP-001: abilities/perms are
/// declared on the [image] line in real buildfiles, the +script
/// line merely starts the binary.
pub struct ExecNode<'a> {
    pub basename: String,
    pub attrs: AttributeSet,
    pub meta: &'a NodeMeta,
    pub node_kind: &'static str,
    pub matched: String,
    /// The invocation counterpart, when the exe is also started.
    pub invocation: Option<&'a ServiceInvocation>,
    /// The file-entry counterpart, when the exe is also installed.
    pub file_entry: Option<&'a FileEntry>,
}

pub fn executable_nodes(root: &BuildfileRoot) -> Vec<ExecNode<'_>> {
    use std::collections::HashMap;
    let mut order: Vec<String> = Vec::new();
    let mut by_key: HashMap<String, ExecNode> = HashMap::new();
    // File entries first (declarations live here).
    for entry in root.image_entries() {
        let ImageEntry::File(f) = entry else { continue };
        let key = f.target_basename().to_ascii_lowercase();
        match by_key.get_mut(&key) {
            Some(node) => {
                node.file_entry = Some(f);
                crate::parser::merge_attrs(&mut node.attrs, f.attrs.clone());
            }
            None => {
                order.push(key.clone());
                by_key.insert(
                    key,
                    ExecNode {
                        basename: f.target_basename().to_string(),
                        attrs: f.attrs.clone(),
                        meta: &f.meta,
                        node_kind: "FileEntry",
                        matched: f.target.clone(),
                        invocation: None,
                        file_entry: Some(f),
                    },
                );
            }
        }
    }
    // Then invocations, merging into same-basename file nodes.
    for inv in root.all_invocations() {
        let key = inv.basename().to_ascii_lowercase();
        match by_key.get_mut(&key) {
            Some(node) => {
                node.invocation = Some(inv);
                crate::parser::merge_attrs(&mut node.attrs, inv.attrs.clone());
            }
            None => {
                order.push(key.clone());
                by_key.insert(
                    key,
                    ExecNode {
                        basename: inv.basename().to_string(),
                        attrs: inv.attrs.clone(),
                        meta: &inv.meta,
                        node_kind: "ServiceInvocation",
                        matched: inv.exe.clone(),
                        invocation: Some(inv),
                        file_entry: None,
                    },
                );
            }
        }
    }
    order
        .into_iter()
        .map(|k| by_key.remove(&k).expect("key inserted"))
        .collect()
}

fn basename_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// All (basename, meta, node_kind, matched, args?) sightings for
/// DEP-style scans across invocations and file entries.
struct Sight<'a> {
    basename: String,
    meta: &'a NodeMeta,
    node_kind: &'static str,
    matched: String,
    args: &'a [String],
}

fn all_sights(root: &BuildfileRoot) -> Vec<Sight<'_>> {
    let mut out = Vec::new();
    for entry in root.image_entries() {
        match entry {
            ImageEntry::File(f) => out.push(Sight {
                basename: f.target_basename().to_string(),
                meta: &f.meta,
                node_kind: "FileEntry",
                matched: f.target.clone(),
                args: &[],
            }),
            ImageEntry::Exec(e) => out.push(Sight {
                basename: e.basename().to_string(),
                meta: &e.meta,
                node_kind: "ServiceInvocation",
                matched: e.exe.clone(),
                args: &e.args,
            }),
        }
    }
    for inv in root.script_invocations(true) {
        out.push(Sight {
            basename: inv.basename().to_string(),
            meta: &inv.meta,
            node_kind: "ServiceInvocation",
            matched: inv.exe.clone(),
            args: &inv.args,
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn dep_finding(
    rule: &'static str,
    sev: LintSeverity,
    s: &Sight,
    matched: &str,
    desc: &str,
    impact: &str,
    suggestion: String,
    fix: Option<String>,
) -> Finding {
    mk(
        rule,
        sev,
        s.meta,
        s.node_kind,
        matched,
        desc,
        impact,
        suggestion,
        fix,
    )
}

/// Category A — deprecated/removed components (DEP-001..010).
pub fn check_deprecated(root: &BuildfileRoot) -> Vec<Finding> {
    let mut out = Vec::new();
    for s in all_sights(root) {
        let b = s.basename.to_ascii_lowercase();
        if b == "slogger" {
            out.push(dep_finding(
                "BF-DEP-001",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`slogger` (slogger1) service present instead of `slogger2`",
                "The slogger binary is absent from SDP 8.0 images; logging silently stops.",
                "Replace `slogger` with `slogger2`. Note slogger2 uses a different startup argument format (buffer registration via -b and related flags).".to_string(),
                Some("slogger2".to_string()),
            ));
        }
        if b == "io-pkt" || b.starts_with("io-pkt") {
            out.push(dep_finding(
                "BF-DEP-002",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`io-pkt` networking service present",
                "io-pkt does not exist in SDP 8.0; the network stack will not start.",
                "Replace with `io-sock` and update driver/flags for the target hardware (flag mapping is not 1:1).".to_string(),
                Some("io-sock".to_string()),
            ));
        }
        if b.starts_with("devnp-") {
            out.push(dep_finding(
                "BF-DEP-003",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`devnp-*` driver present",
                "devnp-* drivers do not exist in this form in SDP 8.0 networking.",
                "Identify the corresponding io-sock driver for the same hardware (check the SDP 8.0 BSP documentation).".to_string(),
                None,
            ));
        }
        if b == "procnto" || b == "procnto-smp" {
            out.push(dep_finding(
                "BF-DEP-004",
                LintSeverity::Error,
                &s,
                &s.matched,
                "Legacy `procnto` process-manager name",
                "The SDP 8.0 process manager binary is procnto-smp-instr; the bare name will not be found.",
                "Use `procnto-smp-instr` as the process-manager entry.".to_string(),
                Some("procnto-smp-instr".to_string()),
            ));
        }
        if b.starts_with("devi-") {
            out.push(dep_finding(
                "BF-DEP-005",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`devi-*` input driver present",
                "devi-* input drivers were removed in SDP 8.0.",
                "Replace with the SDP 8.0 input driver stack for the target hardware (check BSP documentation).".to_string(),
                None,
            ));
        }
        if b == "npm-qnet" || b == "lsm-qnet" {
            out.push(dep_finding(
                "BF-DEP-006",
                LintSeverity::Error,
                &s,
                &s.matched,
                "QNET module (`npm-qnet`/`lsm-qnet`) present",
                "QNET was removed entirely in SDP 8.0.",
                "Remove the QNET module; replace distributed access with sockets or explicit channels.".to_string(),
                None,
            ));
        }
        if b == "qtalk" {
            out.push(dep_finding(
                "BF-DEP-007",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`qtalk` referenced",
                "qtalk was removed in SDP 8.0.",
                "Remove qtalk from the image; use the SDP 8.0-supported remote shell/serial tooling for the BSP.".to_string(),
                None,
            ));
        }
        if b == "io-net" || b.starts_with("io-net") {
            out.push(dep_finding(
                "BF-DEP-008",
                LintSeverity::Error,
                &s,
                &s.matched,
                "`io-net` networking service present",
                "io-net was removed long before SDP 8.0; the service will not start.",
                "Replace with the `io-sock` invocation for the target hardware.".to_string(),
                Some("io-sock".to_string()),
            ));
        }
        if b.starts_with("deva-ctrl") {
            out.push(dep_finding(
                "BF-DEP-009",
                LintSeverity::Warning,
                &s,
                &s.matched,
                "`deva-ctrl-*` legacy audio driver present",
                "The named driver may not exist under SDP 8.0 audio packaging.",
                "Verify the driver has an SDP 8.0 equivalent in the target BSP audio package, and update the name if renamed.".to_string(),
                None,
            ));
        }
        if b.contains("pci-bkwd-compat") {
            out.push(dep_finding(
                "BF-DEP-010",
                LintSeverity::Warning,
                &s,
                &s.matched,
                "Old PCI compatibility bridge (`pci-bkwd-compat`) present",
                "SDP 7.x PCI compatibility bridges do not apply to the SDP 8.0 PCI server model.",
                "Remove the compatibility bridge and use pci_server_connect()/pci_device_find()/pci_device_attach() directly.".to_string(),
                None,
            ));
        }
        // DEP-003 via `-d devnp-…` argument to a networking service.
        for (i, arg) in s.args.iter().enumerate() {
            if arg == "-d" {
                if let Some(dev) = s.args.get(i + 1) {
                    if dev.to_ascii_lowercase().starts_with("devnp-") {
                        out.push(dep_finding(
                            "BF-DEP-003",
                            LintSeverity::Error,
                            &s,
                            dev,
                            "`-d devnp-*` driver argument",
                            "devnp-* drivers do not exist in this form in SDP 8.0 networking.",
                            "Identify the corresponding io-sock driver for the same hardware (check the SDP 8.0 BSP documentation).".to_string(),
                            None,
                        ));
                    }
                }
            }
        }
    }
    out
}

/// Category B — ability security (SEC-001..006).
pub fn check_security(root: &BuildfileRoot, db: &CapabilitiesDb) -> Vec<Finding> {
    let mut out = Vec::new();
    for node in executable_nodes(root) {
        let entry = db.entry_for(&node.basename);
        let required: Vec<&String> = entry
            .map(|e| e.required.iter().collect())
            .unwrap_or_default();
        let declared = &node.attrs.abilities;
        if entry.is_some() && !required.is_empty() {
            let missing: Vec<&String> = required
                .iter()
                .filter(|r| !declared.iter().any(|d| d.eq_ignore_ascii_case(r)))
                .copied()
                .collect();
            if declared.is_empty() {
                // SEC-002: known service, no declarations at all.
                let all = required
                    .iter()
                    .map(|r| r.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                out.push(mk(
                        "BF-SEC-002",
                        LintSeverity::Error,
                        node.meta,
                        node.node_kind,
                        &node.matched,
                        format!(
                            "`{}` requires abilities but declares none",
                            node.basename
                        ),
                        "The service will fail at runtime with permission errors (EPERM) when it uses undeclared capabilities.",
                        format!(
                            "Add an attribute block declaring all required abilities: `[+abilities={all}]`."
                        ),
                        Some(format!("[+abilities={all}]")),
                    ));
            } else {
                // SEC-001: one finding per missing required ability.
                for miss in missing {
                    out.push(mk(
                            "BF-SEC-001",
                            LintSeverity::Error,
                            node.meta,
                            node.node_kind,
                            miss,
                            format!(
                                "`{}` is missing required ability `{miss}`",
                                node.basename
                            ),
                            "The service will receive permission errors (EPERM) when it exercises this capability.",
                            format!(
                                "Add `{miss}` to the abilities attribute: `[+abilities={miss}]` (merge with existing abilities)."
                            ),
                            Some(format!("[+abilities={miss}]")),
                        ));
                }
            }
        }
        // SEC-003: root/world-exec without abilities (unknown executables).
        let world_exec = node.attrs.perms.map(|p| p & 0o001 != 0).unwrap_or(false);
        if entry.is_none() && declared.is_empty() && (world_exec || node.attrs.runs_as_root()) {
            out.push(mk(
                "BF-SEC-003",
                LintSeverity::Warning,
                node.meta,
                node.node_kind,
                &node.matched,
                format!(
                    "`{}` runs privileged (root/world-executable) with no ability declarations",
                    node.basename
                ),
                "In SDP 8.0's ability model a root/world-executable binary with no declared abilities is suspicious and should be explicitly verified.",
                "Confirm this executable truly needs root/world-executable access, or declare the minimal abilities it requires and drop the excess privilege.".to_string(),
                None,
            ));
        }
        // SEC-004: setuid/root + world-writable.
        let world_writable = node.attrs.perms.map(|p| p & 0o002 != 0).unwrap_or(false);
        if node.attrs.runs_as_root() && world_writable {
            out.push(mk(
                "BF-SEC-004",
                LintSeverity::Error,
                node.meta,
                node.node_kind,
                &node.matched,
                format!(
                    "`{}` is setuid/root and world-writable",
                    node.basename
                ),
                "A world-writable setuid binary is a local privilege-escalation vulnerability.",
                "Remove world-write permission (perms should be at most 0755 for setuid binaries) or drop setuid if root is not required.".to_string(),
                None,
            ));
        }
        // SEC-005: unknown ability names (+ did-you-mean).
        for ability in declared {
            if !db.is_known_ability(ability) {
                let suggestion = match db.did_you_mean(ability) {
                    Some(s) => format!(
                        " Unknown ability `{ability}` — did you mean `{s}`? Fix the spelling or add the custom ability to the capabilities database."
                    ),
                    None => format!(
                        " Unknown ability `{ability}` — fix the spelling or add it to the capabilities database if it is a custom ability."
                    ),
                };
                out.push(mk(
                    "BF-SEC-005",
                    LintSeverity::Warning,
                    node.meta,
                    node.node_kind,
                    ability,
                    format!("Unknown ability name `{ability}` on `{}`", node.basename),
                    "A misspelled ability silently grants nothing — the service will still get EPERM at runtime.",
                    suggestion.trim_start().to_string(),
                    None,
                ));
            }
        }
        // SEC-006: io_priv on unrecognized executables.
        if node.attrs.declares("io_priv") && !legit_io_priv(&node.basename) {
            out.push(mk(
                "BF-SEC-006",
                LintSeverity::Warning,
                node.meta,
                node.node_kind,
                "io_priv",
                format!(
                    "`{}` declares broad `io_priv` but is not a recognized I/O driver",
                    node.basename
                ),
                "`io_priv` grants broad I/O port access; on an unrecognized executable it widens the attack surface for no known reason.",
                "Audit why this executable needs io_priv; if it is a custom driver, document it in the capabilities DB, otherwise remove the ability.".to_string(),
                None,
            ));
        }
    }
    out
}

/// Basenames plausibly allowed to declare `io_priv` (documented
/// heuristic — driver-ish names).
fn legit_io_priv(basename: &str) -> bool {
    let b = basename.to_ascii_lowercase();
    ["dev", "io-", "io_", "pci", "driver", "qnx", "iomem", "port"]
        .iter()
        .any(|p| b.contains(p))
}

/// Basenames present among script invocations (started services).
fn script_basenames(root: &BuildfileRoot) -> Vec<String> {
    root.script_invocations(true)
        .iter()
        .map(|i| i.basename().to_ascii_lowercase())
        .collect()
}

/// Category C — required services (SVC-001..008).
pub fn check_services(
    root: &BuildfileRoot,
    db: &CapabilitiesDb,
    ctx: &RuleContext,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let names = script_basenames(root);
    let has = |n: &str| names.iter().any(|x| x == n);

    // SVC-001: slogger2 missing.
    if !has("slogger2") {
        let sev = match ctx.profile {
            ServicesProfile::Minimal => LintSeverity::Warning,
            _ => LintSeverity::Error,
        };
        let meta = first_script_meta(root).unwrap_or_else(|| ctx.root_meta());
        out.push(mk(
            "BF-SVC-001",
            sev,
            &meta,
            "BuildfileRoot",
            "slogger2",
            "No `slogger2` service in the +script section",
            "Without slogger2 all slog2f() logging is silently lost.",
            "Add `slogger2` to the +script section (early, before services that log) with an explicit buffer size (`slogger2 -b <size>`).".to_string(),
            Some("slogger2 -b 64k".to_string()),
        ));
    }
    // SVC-002: slogger2 after a startup-logging service.
    let invocations = root.script_invocations(false);
    if let Some(pos) = invocations.iter().position(|i| i.basename() == "slogger2") {
        for inv in &invocations[..pos] {
            if let Some(entry) = db.entry_for(inv.basename()) {
                if entry.logs_at_startup {
                    out.push(mk(
                        "BF-SVC-002",
                        LintSeverity::Warning,
                        &inv.meta,
                        "ServiceInvocation",
                        &inv.exe,
                        format!(
                            "`{}` logs at startup but starts before `slogger2`",
                            inv.basename()
                        ),
                        "Log messages emitted before slogger2 starts are lost.",
                        "Move `slogger2` earlier in +script (before the first logging service), ideally right after procnto initialization.".to_string(),
                        None,
                    ));
                }
            }
        }
    }
    // SVC-003/004: pipe/random missing (standard+).
    if ctx.profile != ServicesProfile::Minimal {
        if !has("pipe") {
            out.push(missing_service(
                ctx,
                root,
                "BF-SVC-003",
                "pipe",
                "No `pipe` service in the image",
                "Applications using popen(), shell pipelines, or POSIX pipes will fail without the pipe service.",
                "Add `pipe` to the +script section.",
            ));
        }
        if !has("random") {
            out.push(missing_service(
                ctx,
                root,
                "BF-SVC-004",
                "random",
                "No `random` service in the image",
                "Calls to /dev/random or /dev/urandom fail; TLS and secure hashing break.",
                "Add `random` to the +script section (before networking services that consume entropy).",
            ));
        }
    }
    // SVC-005: io-sock before random.
    let idx_of = |n: &str| invocations.iter().position(|i| i.basename() == n);
    if let (Some(io), Some(rand)) = (idx_of("io-sock"), idx_of("random")) {
        if io < rand {
            let inv = invocations[io];
            out.push(mk(
                "BF-SVC-005",
                LintSeverity::Warning,
                &inv.meta,
                "ServiceInvocation",
                &inv.exe,
                "`io-sock` starts before `random`",
                "io-sock uses random number generation during initialization (port randomization); starting it before `random` can cause initialization failures.",
                "Start `random` before `io-sock` in +script.".to_string(),
                None,
            ));
        }
    }
    // SVC-006: POSIX mqueue users without mqueue (documented heuristic).
    if !has("mqueue") {
        let all_bases: Vec<String> = all_sights(root)
            .iter()
            .map(|s| s.basename.to_ascii_lowercase())
            .collect();
        let uses_mq = all_bases
            .iter()
            .any(|b| b.contains("mq_") || b.ends_with("_mq") || b == "mqd" || b.contains("mqueue"));
        if uses_mq {
            out.push(missing_service(
                ctx,
                root,
                "BF-SVC-006",
                "mqueue",
                "POSIX message queue user present but no `mqueue` service",
                "mq_open() consumers will fail without the mqueue service.",
                "Add `mqueue` to the +script section.",
            ));
        }
    }
    // SVC-007: sshd/terminal without devc-pty.
    if !has("devc-pty") {
        let needs_pty = names
            .iter()
            .any(|n| n == "sshd" || n == "dropbear" || n.contains("term"));
        if needs_pty {
            out.push(missing_service(
                ctx,
                root,
                "BF-SVC-007",
                "devc-pty",
                "Terminal service present but no `devc-pty`",
                "SSH/terminal sessions cannot allocate pseudo-terminals without devc-pty.",
                "Add `devc-pty` to the +script section before the terminal service.",
            ));
        }
    }
    // SVC-008: duplicate identical invocations in one script section.
    for section in &root.sections {
        let Section::Script(s) = section else {
            continue;
        };
        for (i, inv) in s.invocations.iter().enumerate() {
            let dup = s.invocations[..i]
                .iter()
                .any(|prev| prev.exe == inv.exe && prev.args == inv.args);
            if dup {
                out.push(mk(
                    "BF-SVC-008",
                    LintSeverity::Warning,
                    &inv.meta,
                    "ServiceInvocation",
                    &inv.exe,
                    format!("Duplicate `{}` invocation in +script", inv.basename()),
                    "Starting the same service twice with identical arguments is almost certainly a copy-paste error.",
                    "Remove the duplicate invocation, or differentiate its arguments if two instances are intended.".to_string(),
                    None,
                ));
            }
        }
    }
    out
}

fn first_script_meta(root: &BuildfileRoot) -> Option<NodeMeta> {
    root.sections.iter().find_map(|s| match s {
        Section::Script(s) => Some(s.meta.clone()),
        _ => None,
    })
}

fn missing_service(
    ctx: &RuleContext,
    root: &BuildfileRoot,
    rule: &'static str,
    name: &str,
    desc: &str,
    impact: &str,
    suggestion: &str,
) -> Finding {
    let meta = first_script_meta(root).unwrap_or_else(|| ctx.root_meta());
    mk(
        rule,
        LintSeverity::Warning,
        &meta,
        "BuildfileRoot",
        name,
        desc,
        impact,
        suggestion,
        Some(name.to_string()),
    )
}

/// Category D — structure/ordering (STR-001..006).
pub fn check_structure(root: &BuildfileRoot, ctx: &RuleContext) -> Vec<Finding> {
    let mut out = Vec::new();

    // STR-001: postload without script.
    let has_script = root.sections.iter().any(|s| match s {
        Section::Script(s) => !s.postload && !s.invocations.is_empty(),
        _ => false,
    });
    for section in &root.sections {
        if let Section::Script(s) = section {
            if s.postload && !s.invocations.is_empty() && !has_script {
                out.push(mk(
                    "BF-STR-001",
                    LintSeverity::Warning,
                    &s.meta,
                    "ScriptSection",
                    "+script_postload",
                    "`+script_postload` present but `+script` is empty",
                    "Postload ordering confusion: postload runs after the boot image loads but before userspace is fully up; using it alone is unusual.",
                    "Move startup commands into +script, or add the intended +script sequence so the two phases are both meaningful.".to_string(),
                    None,
                ));
            }
        }
    }

    // STR-002/003: host-path existence.
    for entry in root.image_entries() {
        let ImageEntry::File(f) = entry else { continue };
        let host = f.effective_host();
        if host.starts_with("${QNX_TARGET}") {
            if let Some(qt) = &ctx.qnx_target {
                let rest = host.trim_start_matches("${QNX_TARGET}");
                let resolved = qt.join(rest.trim_start_matches('/'));
                if !resolved.exists() {
                    out.push(mk(
                        "BF-STR-003",
                        LintSeverity::Warning,
                        &f.meta,
                        "FileEntry",
                        host,
                        format!("`${{QNX_TARGET}}{rest}` does not exist in the SDP target filesystem"),
                        "The referenced 7.x-era utility/library may have been removed in SDP 8.0; the image build will fail or the file will be missing.",
                        "Check the path against the SDP 8.0 target filesystem and update or remove the entry.".to_string(),
                        None,
                    ));
                }
            }
            continue;
        }
        if host.starts_with("${") {
            continue; // build variable: unknown at lint time
        }
        let host_path = Path::new(host);
        let resolved = if host_path.is_absolute() {
            host_path.to_path_buf()
        } else {
            Path::new(&f.meta.file)
                .parent()
                .unwrap_or(Path::new("."))
                .join(host_path)
        };
        if !resolved.exists() {
            out.push(mk(
                "BF-STR-002",
                LintSeverity::Warning,
                &f.meta,
                "FileEntry",
                host,
                format!("Host file `{host}` does not exist"),
                "The file will be missing from the image, causing a boot failure or missing functionality.",
                "Fix the host path or add the file to the build tree.".to_string(),
                None,
            ));
        }
    }

    // STR-004: virtual cpu vs --arch.
    if let Some(arch) = &ctx.arch {
        let arch_l = arch.to_ascii_lowercase();
        if !arch_l.is_empty() && arch_l != "both" {
            for section in &root.sections {
                if let Section::Image(s) = section {
                    if s.virtual_ {
                        if let Some(cpu) = &s.cpu {
                            if !cpu.eq_ignore_ascii_case(arch) {
                                out.push(mk(
                                    "BF-STR-004",
                                    LintSeverity::Info,
                                    &s.meta,
                                    "ImageSection",
                                    cpu,
                                    format!(
                                        "`[virtual]` cpu `{cpu}` differs from --arch `{arch}`"
                                    ),
                                    "Cross-architecture builds are legitimate; this is a notification, not a problem.",
                                    "If the mismatch is unintentional, align the [virtual] cpu with the target architecture.".to_string(),
                                    None,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // STR-005: include depth > 5 (one finding per file).
    let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut consider = |meta: &NodeMeta, out: &mut Vec<Finding>| {
        if meta.include_depth > 5 && !seen_files.contains(&meta.file) {
            seen_files.insert(meta.file.clone());
            out.push(mk(
                "BF-STR-005",
                LintSeverity::Warning,
                meta,
                "FileEntry",
                &meta.file,
                format!(
                    "Include chain reaches depth {} (> 5) at `{}`",
                    meta.include_depth, meta.file
                ),
                "Deep include chains make buildfiles hard to understand and maintain.",
                "Flatten the include structure or inline the deepest includes.".to_string(),
                None,
            ));
        }
    };
    for entry in root.image_entries() {
        consider(entry.meta(), &mut out);
    }
    for inv in root.all_invocations() {
        consider(&inv.meta, &mut out);
    }

    // STR-006: background launch without waitfor before a dependent.
    for section in &root.sections {
        let Section::Script(s) = section else {
            continue;
        };
        for (i, inv) in s.invocations.iter().enumerate() {
            if !inv.background {
                continue;
            }
            let mut waits = false;
            let mut dependent: Option<&ServiceInvocation> = None;
            for next in &s.invocations[i + 1..] {
                if next.is_waitfor() {
                    waits = true;
                    break;
                }
                if is_dependent(next) {
                    dependent = Some(next);
                    break;
                }
            }
            if let Some(dep) = dependent {
                if !waits {
                    out.push(mk(
                        "BF-STR-006",
                        LintSeverity::Warning,
                        &inv.meta,
                        "ServiceInvocation",
                        &inv.exe,
                        format!(
                            "`{}` launched in background with no `waitfor` before `{}`",
                            inv.basename(),
                            dep.basename()
                        ),
                        "Background-launched services are not ready when the next line executes; the dependent service may fail to connect.",
                        "Add a `waitfor /dev/<device>` (or `/dev/socket`) line after the background launch, before the dependent service.".to_string(),
                        None,
                    ));
                }
            }
        }
    }
    out
}

/// Services that typically depend on a predecessor being ready
/// (documented heuristic for BF-STR-006).
fn is_dependent(inv: &ServiceInvocation) -> bool {
    let b = inv.basename().to_ascii_lowercase();
    b.starts_with("io-")
        || b.starts_with("devc-")
        || b.starts_with("devn-")
        || b == "slogger2"
        || b == "slogger"
}

/// Category E — best practices (BP-001..005).
pub fn check_best_practices(root: &BuildfileRoot, ctx: &RuleContext) -> Vec<Finding> {
    let mut out = Vec::new();

    // BP-001: executable nodes without perms anywhere.
    for node in executable_nodes(root) {
        // `waitfor` is a script pseudo-command, not a program.
        if node.invocation.as_ref().is_some_and(|inv| inv.is_waitfor()) {
            continue;
        }
        if node.attrs.perms.is_none() {
            out.push(mk(
                "BF-BP-001",
                LintSeverity::Info,
                node.meta,
                node.node_kind,
                &node.matched,
                format!(
                    "`{}` has no explicit `perms` attribute",
                    node.basename
                ),
                "Default permissions are used, which may be wrong for production images.",
                "Declare permissions explicitly (e.g. `[perms=0755]`), especially for setuid or device-accessing binaries.".to_string(),
                None,
            ));
        }
    }

    // BP-002: slogger2 without -b.
    for inv in root.script_invocations(true) {
        if inv.basename() == "slogger2" && !inv.args.iter().any(|a| a == "-b") {
            out.push(mk(
                "BF-BP-002",
                LintSeverity::Info,
                &inv.meta,
                "ServiceInvocation",
                &inv.exe,
                "`slogger2` started without `-b` buffer-size argument",
                "The default buffer allocation may waste memory or drop messages under load in production images.",
                "Pass an explicit buffer size, e.g. `slogger2 -b 64k`, sized for the target's log volume.".to_string(),
                Some("slogger2 -b 64k".to_string()),
            ));
        }
    }

    // BP-003: nice -n <= -20 without priority attribute.
    for inv in root.script_invocations(true) {
        if inv.basename() == "nice" && inv.attrs.priority.is_none() {
            let mut val: Option<i32> = None;
            for (i, a) in inv.args.iter().enumerate() {
                if a == "-n" {
                    val = inv.args.get(i + 1).and_then(|v| v.parse().ok());
                }
            }
            if let Some(v) = val {
                if v <= -20 {
                    out.push(mk(
                        "BF-BP-003",
                        LintSeverity::Info,
                        &inv.meta,
                        "ServiceInvocation",
                        &inv.exe,
                        format!("`nice -n {v}` sets highest priority without a `priority` attribute"),
                        "Priority should be set via QNX scheduler attributes in a real-time environment, not the POSIX nice command.",
                        "Replace `nice -n -20` with a buildfile `priority=` attribute (and scheduler class if needed).".to_string(),
                        None,
                    ));
                }
            }
        }
    }

    // BP-004: no shell in image.
    let names = script_basenames(root);
    let shells = ["sh", "ksh", "bash", "csh", "tcsh", "mksh"];
    if !names.iter().any(|n| shells.contains(&n.as_str())) {
        let meta = first_script_meta(root).unwrap_or_else(|| ctx.root_meta());
        out.push(mk(
            "BF-BP-004",
            LintSeverity::Info,
            &meta,
            "BuildfileRoot",
            "shell",
            "No shell (`ksh`/`sh`/…) in the image",
            "Shell-less production images are a legitimate hardening choice; noted as an advisory only.",
            "If shell access is wanted for field debugging, add `ksh` to the image; otherwise this advisory can be ignored.".to_string(),
            None,
        ));
    }

    // BP-005: shared library seemingly unused (INFO, high FP by design).
    let inv_text: Vec<String> = root
        .script_invocations(true)
        .iter()
        .map(|i| format!("{} {}", i.exe, i.args.join(" ")).to_ascii_lowercase())
        .collect();
    for entry in root.image_entries() {
        let ImageEntry::File(f) = entry else { continue };
        let target_l = f.target.to_ascii_lowercase();
        let is_so = target_l.contains(".so.") || target_l.ends_with(".so");
        if !is_so {
            continue;
        }
        let base = f.target_basename().to_ascii_lowercase();
        let stem = base
            .split(".so")
            .next()
            .unwrap_or(&base)
            .trim_start_matches("lib")
            .to_string();
        if stem.is_empty() {
            continue;
        }
        let used = inv_text.iter().any(|t| t.contains(&stem))
            || root.image_entries().iter().any(|other| {
                other.meta() != &f.meta
                    && matches!(other, ImageEntry::File(o) if o.target.to_ascii_lowercase().contains(&stem))
            });
        if !used {
            out.push(mk(
                "BF-BP-005",
                LintSeverity::Info,
                &f.meta,
                "FileEntry",
                &f.target,
                format!("Shared library `{}` appears unused", f.target_basename()),
                "An unused library wastes image space; the check cannot see indirect linkage, so this is advisory only.",
                "Remove the library if it is truly unused, or ignore this advisory if linkage is indirect.".to_string(),
                None,
            ));
        }
    }
    out
}

/// Basename helper re-exported for report capability table.
pub fn exe_basename(path: &str) -> &str {
    basename_of(path)
}
