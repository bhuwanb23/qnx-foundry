//! §6.3/§6.4 — the migration pattern database.
//!
//! All 59 patterns across the ten categories, transcribed from the
//! spec's category sections: detection engine, severity, scope,
//! and the human-facing description / impact / replacement text.
//! IDs are permanent (`MIGRATE-<CAT>-NNN`, never reused — §6.4).
//!
//! Base confidences follow the §6.6 table by detection method:
//! Engine B calls/includes HIGH, Engine B identifiers MEDIUM_HIGH,
//! Engine A code-region MEDIUM, Engine A string-literal LOW.
//! Runtime context modifiers (§6.6) apply later; the guard map
//! needed for them is already recorded on findings.

use crate::types::{
    AstQuery, Category, Confidence, EngineKind, FileClass, MatchScope, Pattern, Severity,
};

const SRC_HDR: &[FileClass] = &[FileClass::Source, FileClass::Header];
const BUILD: &[FileClass] = &[FileClass::QnxBuildfile, FileClass::BuildSystem];
const BUILD_SCRIPT: &[FileClass] = &[
    FileClass::QnxBuildfile,
    FileClass::BuildSystem,
    FileClass::Script,
];
const ALL_CLASSES: &[FileClass] = &[
    FileClass::Source,
    FileClass::Header,
    FileClass::BuildSystem,
    FileClass::QnxBuildfile,
    FileClass::Script,
];

/// Every pattern in the database, in category order.
pub fn all_patterns() -> Vec<Pattern> {
    let mut v = Vec::with_capacity(59);
    v.extend(net_patterns());
    v.extend(interrupt_patterns());
    v.extend(qnet_patterns());
    v.extend(util_patterns());
    v.extend(libc_patterns());
    v.extend(procnto_patterns());
    v.extend(logging_patterns());
    v.extend(audio_patterns());
    v.extend(driver_patterns());
    v.extend(misc_patterns());
    v
}

#[allow(clippy::too_many_arguments)] // positional §6.4 record builder, table-driven
fn p(
    num: u16,
    category: Category,
    engine: EngineKind,
    regex: Option<&'static str>,
    ast_query: Option<AstQuery>,
    scope: MatchScope,
    file_categories: &'static [FileClass],
    context_confirmation: Option<(&'static str, usize)>,
    severity: Severity,
    base_confidence: Confidence,
    short_description: &'static str,
    impact_statement: &'static str,
    replacement_strategy: &'static str,
    before_example: &'static str,
    after_example: &'static str,
) -> Pattern {
    // Leak-free ID construction: the DB is built once per scan()
    // call in tests and cached behind OnceLock in production paths
    // via `all_patterns`; IDs must be &'static, so they are formed
    // from a const table instead — see `id_for`.
    Pattern {
        id: id_for(category, num),
        num,
        category,
        engine,
        regex,
        ast_query,
        scope,
        file_categories,
        context_confirmation,
        severity,
        base_confidence,
        short_description,
        impact_statement,
        replacement_strategy,
        before_example,
        after_example,
        deprecated_since: None,
    }
}

/// Permanent pattern IDs (§6.4). A const table (not formatting) so
/// every ID is a genuine `&'static str`.
fn id_for(category: Category, num: u16) -> &'static str {
    match (category, num) {
        (Category::Net, 1) => "MIGRATE-NET-001",
        (Category::Net, 2) => "MIGRATE-NET-002",
        (Category::Net, 3) => "MIGRATE-NET-003",
        (Category::Net, 4) => "MIGRATE-NET-004",
        (Category::Net, 5) => "MIGRATE-NET-005",
        (Category::Net, 6) => "MIGRATE-NET-006",
        (Category::Net, 7) => "MIGRATE-NET-007",
        (Category::Interrupt, 1) => "MIGRATE-INT-001",
        (Category::Interrupt, 2) => "MIGRATE-INT-002",
        (Category::Interrupt, 3) => "MIGRATE-INT-003",
        (Category::Interrupt, 4) => "MIGRATE-INT-004",
        (Category::Interrupt, 5) => "MIGRATE-INT-005",
        (Category::Qnet, 1) => "MIGRATE-QNET-001",
        (Category::Qnet, 2) => "MIGRATE-QNET-002",
        (Category::Qnet, 3) => "MIGRATE-QNET-003",
        (Category::Qnet, 4) => "MIGRATE-QNET-004",
        (Category::Qnet, 5) => "MIGRATE-QNET-005",
        (Category::Qnet, 6) => "MIGRATE-QNET-006",
        (Category::Utilities, 1) => "MIGRATE-UTIL-001",
        (Category::Utilities, 2) => "MIGRATE-UTIL-002",
        (Category::Utilities, 3) => "MIGRATE-UTIL-003",
        (Category::Utilities, 4) => "MIGRATE-UTIL-004",
        (Category::Utilities, 5) => "MIGRATE-UTIL-005",
        (Category::Utilities, 6) => "MIGRATE-UTIL-006",
        (Category::Libc, 1) => "MIGRATE-LIBC-001",
        (Category::Libc, 2) => "MIGRATE-LIBC-002",
        (Category::Libc, 3) => "MIGRATE-LIBC-003",
        (Category::Libc, 4) => "MIGRATE-LIBC-004",
        (Category::Libc, 5) => "MIGRATE-LIBC-005",
        (Category::Procnto, 1) => "MIGRATE-PROC-001",
        (Category::Procnto, 2) => "MIGRATE-PROC-002",
        (Category::Procnto, 3) => "MIGRATE-PROC-003",
        (Category::Procnto, 4) => "MIGRATE-PROC-004",
        (Category::Procnto, 5) => "MIGRATE-PROC-005",
        (Category::Procnto, 6) => "MIGRATE-PROC-006",
        (Category::Logging, 1) => "MIGRATE-LOG-001",
        (Category::Logging, 2) => "MIGRATE-LOG-002",
        (Category::Logging, 3) => "MIGRATE-LOG-003",
        (Category::Logging, 4) => "MIGRATE-LOG-004",
        (Category::Logging, 5) => "MIGRATE-LOG-005",
        (Category::Logging, 6) => "MIGRATE-LOG-006",
        (Category::Logging, 7) => "MIGRATE-LOG-007",
        (Category::Logging, 8) => "MIGRATE-LOG-008",
        (Category::Audio, 1) => "MIGRATE-AUD-001",
        (Category::Audio, 2) => "MIGRATE-AUD-002",
        (Category::Audio, 3) => "MIGRATE-AUD-003",
        (Category::Drivers, 1) => "MIGRATE-DRV-001",
        (Category::Drivers, 2) => "MIGRATE-DRV-002",
        (Category::Drivers, 3) => "MIGRATE-DRV-003",
        (Category::Drivers, 4) => "MIGRATE-DRV-004",
        (Category::Drivers, 5) => "MIGRATE-DRV-005",
        (Category::Drivers, 6) => "MIGRATE-DRV-006",
        (Category::Misc, 1) => "MIGRATE-MISC-001",
        (Category::Misc, 2) => "MIGRATE-MISC-002",
        (Category::Misc, 3) => "MIGRATE-MISC-003",
        (Category::Misc, 4) => "MIGRATE-MISC-004",
        (Category::Misc, 5) => "MIGRATE-MISC-005",
        (Category::Misc, 6) => "MIGRATE-MISC-006",
        (Category::Misc, 7) => "MIGRATE-MISC-007",
        _ => "MIGRATE-UNK-000",
    }
}

fn net_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Net, EngineKind::A, Some(r"\bio-pkt(?:-v4-hc|-v6-hc|-v4|-v6)?\b"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "io-pkt service name reference",
          "The io-pkt binary does not exist in SDP 8.0; the network stack will not start.",
          "Replace with the equivalent io-sock invocation. Flag mapping between io-pkt and io-sock is not 1:1; the -d driver flag value may also need updating.",
          "io-pkt -ptcpip -d e1000", "io-sock -d e1000"),
        p(2, C::Net, EngineKind::A, Some(r"\bdevnp-[\w.-]+"), None,
          MatchScope::Any, BUILD, None, Severity::Breaking, Confidence::Medium,
          "devnp-* driver module reference",
          "devnp-* drivers do not exist in this form in SDP 8.0 networking.",
          "Identify the corresponding io-sock driver for the same hardware. Some devnp drivers were renamed; check the SDP 8.0 BSP documentation for the target hardware.",
          "devnp-e1000.so", "io-sock driver for the target NIC (see BSP docs)"),
        p(3, C::Net, EngineKind::B, None, Some(AstQuery::IncludeAnyOf(&["netdrvr", "nw_", "io-pkt", "qusbnet"])),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "Internal io-pkt header include",
          "These internal headers do not exist in SDP 8.0; the file will not compile.",
          "Rewrite the driver against io-sock's driver development interface; the internal io-pkt headers have no SDP 8.0 equivalents.",
          "#include <io-pkt/nw_ddk.h>", "io-sock driver development headers"),
        p(4, C::Net, EngineKind::A, Some(r"\bio-net\b"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "io-net service name reference",
          "io-net was removed long before SDP 8.0; the service will not start.",
          "Replace with the io-sock invocation for the target hardware.",
          "io-net -ptcpip", "io-sock"),
        p(5, C::Net, EngineKind::AB, Some(r"\bnpt_[\w]+"), Some(AstQuery::CallPrefix("npt_")),
          MatchScope::CodeRegion, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "npt_* Network Protocol Transport API use",
          "The internal io-pkt module API has no SDP 8.0 equivalent.",
          "No shim exists: this indicates a custom network driver that must be rewritten for io-sock.",
          "npt_register(...)", "io-sock driver interface"),
        p(6, C::Net, EngineKind::A, Some(r"\bmount\b[^\n]*-t\s+io-(?:pkt|net)\b"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "mount -t io-pkt / io-net invocation",
          "Mounting these filesystem/driver types will fail on SDP 8.0.",
          "Start io-sock instead of mounting io-pkt/io-net.",
          "mount -t io-pkt /dev/io-net", "io-sock (started by the image buildfile)"),
        // radius huge => file-wide context confirmation (see engine_a docs)
        p(7, C::Net, EngineKind::A, Some(r"\bifconfig\b[^\n]*\ben[0-9]\b"), None,
          MatchScope::Any, BUILD_SCRIPT, Some((r"io-pkt", 1_000_000)), Severity::Warning, Confidence::Medium,
          "ifconfig enN interface name with io-pkt present",
          "Interface naming may differ under io-sock configurations.",
          "Verify interface names against the io-sock configuration for the target BSP.",
          "ifconfig en0 up", "ifconfig <io-sock-assigned name> up"),
    ]
}

fn interrupt_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Interrupt, EngineKind::B, None, Some(AstQuery::CallExact("InterruptAttach")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "InterruptAttach() call",
          "InterruptAttach() was removed in SDP 8.0; shared-IRQ fast-path handlers no longer exist.",
          "Redesign as InterruptAttachEvent() with a struct sigevent configured for pulse delivery; a thread blocks on MsgReceivePulse() or InterruptWait() and responds per interrupt. This is a restructure, not a rename.",
          "InterruptAttach(vector, handler, NULL, NULL, NULL)", "InterruptAttachEvent(vector, &event, 0)"),
        p(2, C::Interrupt, EngineKind::B, None, Some(AstQuery::Identifier("SIGEV_INTR")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::MediumHigh,
          "SIGEV_INTR with InterruptAttach (legacy interrupt model)",
          "SIGEV_INTR was designed for the removed InterruptAttach() model.",
          "Restructure interrupt delivery around InterruptAttachEvent() pulse delivery; do not carry SIGEV_INTR event initializers over unchanged.",
          ".event.sigev_code = _PULSE_CODE_DISCONNECT; SIGEV_INTR(event)", "InterruptAttachEvent(...) with pulse sigevent"),
        p(3, C::Interrupt, EngineKind::B, None, Some(AstQuery::CallExact("InterruptWait")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "InterruptWait() paired with InterruptAttach()",
          "InterruptWait semantics changed when InterruptAttach was removed; the pair must migrate together.",
          "Migrate the pair together to InterruptAttachEvent() pulse delivery.",
          "InterruptWait()", "pulse receive loop after InterruptAttachEvent()"),
        p(4, C::Interrupt, EngineKind::B, None, Some(AstQuery::Identifier("SIGEV_INTR")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::MediumHigh,
          "SIGEV_INTR used without InterruptAttach",
          "May indicate legacy pulse/interrupt delivery patterns tied to the removed interrupt model.",
          "Review the usage; SIGEV_INTR exists in SDP 8.0 but was often used with the removed InterruptAttach model.",
          "SIGEV_INTR(&event)", "reviewed sigevent construction"),
        p(5, C::Interrupt, EngineKind::B, None, Some(AstQuery::CallExact("InterruptAttachArray")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "InterruptAttachArray() call",
          "The array variant was also removed in SDP 8.0.",
          "Replace with per-IRQ InterruptAttachEvent() registrations and pulse delivery.",
          "InterruptAttachArray(cfg, handler, ...)", "InterruptAttachEvent per IRQ"),
    ]
}

fn qnet_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Qnet, EngineKind::B, None, Some(AstQuery::IncludeContains("qnet")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "sys/qnet.h (or qnet path) include",
          "QNET was removed entirely in SDP 8.0; this header does not exist.",
          "No equivalent exists: re-implement distributed communication using TCP/IP sockets, message passing over a manually established channel, or middleware.",
          "#include <sys/qnet.h>", "explicit socket/channel setup"),
        p(2, C::Qnet, EngineKind::B, None, Some(AstQuery::CallPrefix("Qnet")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "Qnet* management API call",
          "Qnet* calls have no SDP 8.0 equivalents and will not link.",
          "Replace the QNET management functions with an explicit connection/name-service design (see MIGRATE-QNET-001).",
          "QnetPathResolve(...)", "explicit channel/socket resolution"),
        p(3, C::Qnet, EngineKind::A, Some(r"/net/[\w.-]+"), None,
          MatchScope::StringLiteral, SRC_HDR, None, Severity::Breaking, Confidence::Low,
          "/net/ path prefix string literal",
          "The /net/ namespace is not mounted on SDP 8.0; open() returns ENOENT silently at runtime.",
          "Redesign the distributed access pattern using an explicit socket connection or name-service-based lookup.",
          "\"/net/remotenode/dev/ser1\"", "socket-connected endpoint path"),
        p(4, C::Qnet, EngineKind::B, None, Some(AstQuery::IdentifierAnyOf(&["ND_LOCAL_NODE", "nd_alloc", "nd_free", "nd_query", "nd_resolve"])),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::MediumHigh,
          "Node-descriptor (nd_*) API use",
          "Node descriptor APIs were part of removed QNET and do not exist in SDP 8.0.",
          "Replace remote-node addressing with explicit connections; remove node-descriptor usage.",
          "nd_query(...)", "explicit connection setup"),
        p(5, C::Qnet, EngineKind::B, None, Some(AstQuery::CallPrefix("netmgr_")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "netmgr_* network manager API call",
          "The QNET network manager API has no SDP 8.0 equivalent.",
          "Remove netmgr_* usage; establish communication explicitly.",
          "netmgr_node_attach(...)", "explicit connection setup"),
        p(6, C::Qnet, EngineKind::A, Some(r"\b(?:npm-qnet|lsm-qnet)\b"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "npm-qnet / lsm-qnet module reference",
          "These modules do not exist in SDP 8.0 images; startup will fail.",
          "Remove the module load; re-implement distribution over sockets/message passing.",
          "npm-qnet &", "(removed; explicit networking instead)"),
    ]
}

fn util_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Utilities, EngineKind::A, Some(r"\bqtalk\b"), None,
          MatchScope::Any, ALL_CLASSES, None, Severity::Breaking, Confidence::Medium,
          "qtalk reference",
          "qtalk no longer ships with SDP 8.0.",
          "Replace qtalk with an SSH session or an SDP 8.0-supported serial tool. In documentation/comments this is usually only informational.",
          "qtalk -m /dev/ser1", "ssh to the target, or a supported serial console tool"),
        p(2, C::Utilities, EngineKind::A, Some(r"\bqconn\b"), None,
          MatchScope::Any, &[FileClass::Script, FileClass::QnxBuildfile, FileClass::BuildSystem, FileClass::Source],
          None, Severity::Warning, Confidence::Medium,
          "qconn reference",
          "qconn is not reliably available in all SDP 8.0 configurations.",
          "Prefer SSH-based access for remote debugging.",
          "qconn 8000", "sshd access"),
        p(3, C::Utilities, EngineKind::A, Some(r"\bdevi-[\w.-]+"), None,
          MatchScope::Any, BUILD, None, Severity::Breaking, Confidence::Medium,
          "devi-* input driver reference",
          "The devi-* input driver model was replaced in SDP 8.0.",
          "Migrate to the io-hid subsystem for input devices.",
          "devi-hirun kbd &", "io-hid based input"),
        p(4, C::Utilities, EngineKind::A, Some(r"\bio-hid\b"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "io-hid with legacy configuration syntax",
          "Legacy io-hid configuration syntax is incompatible with SDP 8.0.",
          "Update the io-hid invocation to SDP 8.0 configuration syntax.",
          "io-hid -d kbd (legacy syntax)", "io-hid (SDP 8.0 syntax)"),
        p(5, C::Utilities, EngineKind::A, Some(r"\bio-blk\b"), None,
          MatchScope::Any, BUILD, None, Severity::Warning, Confidence::Medium,
          "io-blk reference with legacy startup parameters",
          "The block I/O service changed startup parameters between SDP versions.",
          "Verify io-blk startup flags against the SDP 8.0 documentation for the target BSP.",
          "io-blk legacy flags", "io-blk SDP 8.0 flags"),
        p(6, C::Utilities, EngineKind::A, Some(r"\bpidin\b[^\n]*\s-p\b"), None,
          MatchScope::Any, &[FileClass::Script], None, Severity::Warning, Confidence::Medium,
          "pidin -p invocation",
          "pidin -p behavior changed in SDP 8.0.",
          "Verify pidin flag usage against SDP 8.0 pidin documentation.",
          "pidin -p", "reviewed pidin invocation"),
    ]
}

fn libc_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Libc, EngineKind::A, Some(r"libc\.so\.5\b"), None,
          MatchScope::Any, ALL_CLASSES, None, Severity::Breaking, Confidence::Medium,
          "Hardcoded libc.so.5 reference",
          "SDP 8.0 uses libc.so.6; libc.so.5 will not be found.",
          "Use libc.so.6 or, better, avoid hardcoding the version and rely on standard linker flags.",
          "\"libc.so.5\"", "libc.so.6 (or unversioned -lc via toolchain defaults)"),
        p(2, C::Libc, EngineKind::A, Some(r"ldqnx\.so\.2\b"), None,
          MatchScope::Any, ALL_CLASSES, None, Severity::Breaking, Confidence::Medium,
          "ldqnx.so.2 runtime loader path",
          "The ELF runtime linker path changed for 64-bit targets in SDP 8.0.",
          "Do not hardcode the loader path; it is controlled by the toolchain.",
          "/usr/lib/ldqnx.so.2", "toolchain-provided interpreter path"),
        p(3, C::Libc, EngineKind::B, None, Some(AstQuery::LibcMinorCompare),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::MediumHigh,
          "__LIBC_MINOR__ <= 5 version guard",
          "Guards may exclude SDP 8.0 from code paths that are valid for it.",
          "Review the conditional: SDP 8.0's libc is version 6, so <= 5 tests misclassify the target.",
          "#if __LIBC_MINOR__ <= 5", "#if __LIBC_MINOR__ >= 6 (reviewed)"),
        p(4, C::Libc, EngineKind::A, Some(r"(?:^|\s)-lc\b"), None,
          MatchScope::Any, &[FileClass::BuildSystem], None, Severity::Warning, Confidence::Medium,
          "Explicit -lc linker flag",
          "Explicitly linking libc can cause link-order issues with the changed SDP 8.0 libc.",
          "Remove the explicit -lc; the toolchain links libc by default.",
          "LIBS += -lc", "LIBS += (no -lc)"),
        p(5, C::Libc, EngineKind::B, None, Some(AstQuery::DlopenVersionedLibc),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "dlopen of versioned libc name",
          "dlopen(\"libc.so.5\") will fail to find the library on SDP 8.0.",
          "Use dlopen(NULL, ...) to access symbols in the already-loaded libc.",
          "dlopen(\"libc.so.5\", RTLD_NOW)", "dlopen(NULL, RTLD_NOW)"),
    ]
}

fn procnto_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Procnto, EngineKind::A, Some(r"\bprocnto(?:\s|[^-\w])"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "procnto binary name reference",
          "The SDP 8.0 process manager binary is procnto-smp-instr; bare procnto will not be found.",
          "Reference procnto-smp-instr in buildfiles/startup configuration.",
          "procnto -v", "procnto-smp-instr -v"),
        p(2, C::Procnto, EngineKind::A, Some(r"\bprocnto-smp(?:\s|[^-\w])"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Warning, Confidence::Medium,
          "procnto-smp without -instr suffix",
          "The instrumented variant is the SDP 8.0 standard; the plain SMP binary may not be available.",
          "Use procnto-smp-instr unless the target image explicitly provides procnto-smp.",
          "procnto-smp", "procnto-smp-instr"),
        p(3, C::Procnto, EngineKind::B, None, Some(AstQuery::Macro("_SYSPAGE_ENTRY")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::MediumHigh,
          "_SYSPAGE_ENTRY() syspage access",
          "Some syspage entries were removed or restructured between SDP 7.x and 8.0.",
          "Verify each accessed syspage entry against the SDP 8.0 syspage reference.",
          "SYSPAGE_ENTRY(qtime)", "verified SDP 8.0 syspage entry access"),
        p(4, C::Procnto, EngineKind::B, None, Some(AstQuery::Identifier("POSIX_SPAWN_SETSCHEDULER")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::MediumHigh,
          "POSIX_SPAWN_SETSCHEDULER without POSIX_SPAWN_SETSIGDEF",
          "The interaction of these spawn flags changed in SDP 8.0 and can cause unexpected scheduler behavior.",
          "Set scheduler and signal-default flags together and review their SDP 8.0 interaction.",
          "posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSCHEDULER)", "flags incl. POSIX_SPAWN_SETSIGDEF (reviewed)"),
        p(5, C::Procnto, EngineKind::B, None, Some(AstQuery::SysconfOnlnEqualsOne),
          MatchScope::Any, SRC_HDR, None, Severity::Info, Confidence::High,
          "sysconf(_SC_NPROCESSORS_ONLN) == 1 single-CPU assumption",
          "Indicates single-CPU assumptions that may misbehave under mandatory SMP.",
          "Review the comparison; SDP 8.0 systems commonly expose multiple CPUs.",
          "sysconf(_SC_NPROCESSORS_ONLN) == 1", ">= 1 (SMP-aware)"),
        p(6, C::Procnto, EngineKind::B, None, Some(AstQuery::ThreadCtlRunmaskLiteral),
          MatchScope::Any, SRC_HDR, None, Severity::Info, Confidence::High,
          "Hardcoded small CPU affinity mask in ThreadCtl",
          "Masks assuming fewer than 4 CPUs may need widening for SDP 8.0 SMP systems.",
          "Size affinity masks from the detected CPU count instead of hardcoding small literals.",
          "ThreadCtl(_NTO_TCTL_RUNMASK, 0x3)", "ThreadCtl(_NTO_TCTL_RUNMASK, computed_mask)"),
    ]
}

fn logging_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Logging, EngineKind::B, None, Some(AstQuery::IncludeContains("sys/slog.h")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "slogger1 header include (<sys/slog.h>)",
          "<sys/slog.h> does not exist in SDP 8.0; the file will not compile.",
          "Replace with <sys/slog2.h>, register a buffer via slog2_register(), and pass the handle to slog2f().",
          "#include <sys/slog.h>", "#include <sys/slog2.h>"),
        p(2, C::Logging, EngineKind::B, None, Some(AstQuery::CallExact("slogf")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "slogf() logging call",
          "slogf() does not exist in SDP 8.0's slogger2 model.",
          "Register a buffer with slog2_register() and use slog2f() with the returned handle.",
          "slogf(_SLOG_SETCODE(...), 1, \"ready\")", "slog2f(buf, SLOG2_INFO, \"ready\")"),
        p(3, C::Logging, EngineKind::B, None, Some(AstQuery::CallAnyOf(&["openlog", "syslog", "closelog"])),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "POSIX syslog API (openlog/syslog/closelog)",
          "Routing changed in SDP 8.0; messages may not appear in slog2info output.",
          "Verify syslog routing on SDP 8.0 or migrate to slog2f().",
          "syslog(LOG_INFO, \"ready\")", "slog2f(buf, SLOG2_INFO, \"ready\") (or verified syslog)"),
        p(4, C::Logging, EngineKind::B, None, Some(AstQuery::IdentifierPrefix("SLOG_")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::MediumHigh,
          "SLOG_* slogger1 severity constants",
          "SLOG_* constants are not defined in SDP 8.0 headers.",
          "Rename to SLOG2_* equivalents — note the numeric values differ, so direct integer substitution is incorrect.",
          "SLOG_DEBUG", "SLOG2_DEBUG"),
        p(5, C::Logging, EngineKind::B, None, Some(AstQuery::CallAnyOf(&["slog_init", "slog_set_verbose"])),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "slog_init()/slog_set_verbose() call",
          "These initialization functions have no slogger2 equivalents.",
          "Use slog2_register() with a buffer configuration structure instead of slogger1 initialization.",
          "slog_init()", "slog2_register(&config)"),
        p(6, C::Logging, EngineKind::A, Some(r"\bslogger(?:\s|[^-\w])"), None,
          MatchScope::Any, BUILD_SCRIPT, None, Severity::Breaking, Confidence::Medium,
          "slogger service name in buildfile/script",
          "The slogger binary is absent from SDP 8.0 images.",
          "Replace with slogger2, noting the buffer configuration syntax also differs.",
          "slogger &", "slogger2 &"),
        p(7, C::Logging, EngineKind::B, None, Some(AstQuery::Macro("_SLOG_SETCODE")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::MediumHigh,
          "_SLOG_SETCODE() macro use",
          "_SLOG_SETCODE is not defined in SDP 8.0 headers.",
          "slogger2 uses a different facility/buffer code scheme via slog2_register() configuration.",
          "_SLOG_SETCODE(_SLOG_USER, 1)", "slog2 buffer configuration"),
        p(8, C::Logging, EngineKind::B, None, Some(AstQuery::IncludeContains("sys/slogcodes.h")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "slogcodes.h include",
          "This slogger1 header does not exist in SDP 8.0.",
          "Replace with <sys/slog2.h> and the slog2 registration model.",
          "#include <sys/slogcodes.h>", "#include <sys/slog2.h>"),
    ]
}

fn audio_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Audio, EngineKind::A, Some(r"\bdeva-ctrl-[\w.-]*"), None,
          MatchScope::Any, BUILD, None, Severity::Warning, Confidence::Medium,
          "deva-ctrl-* legacy audio driver name",
          "Verify whether the named driver has an SDP 8.0 equivalent in the target BSP audio package.",
          "Check the SDP 8.0 BSP audio driver package for the corresponding driver name.",
          "deva-ctrl-ac97.so", "SDP 8.0 audio driver (BSP-dependent)"),
        p(2, C::Audio, EngineKind::B, None, Some(AstQuery::IncludeContains("ado_")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "ado_*.h internal audio driver header include",
          "The ADO internal API changed between SDP versions.",
          "Custom audio drivers will need API-level review against the SDP 8.0 ADO interface.",
          "#include <ado_dma.h>", "reviewed SDP 8.0 audio driver API"),
        p(3, C::Audio, EngineKind::A, Some(r"\bio-audio\b"), None,
          MatchScope::Any, BUILD, Some((r"\b(?:dev|card|rate|channels)\s*=", 5)),
          Severity::Warning, Confidence::Medium,
          "io-audio legacy configuration block",
          "Legacy io-audio option syntax may be rejected by SDP 8.0 io-audio.",
          "Update the io-audio configuration block to SDP 8.0 syntax.",
          "io-audio dev=... rate=...", "io-audio (SDP 8.0 syntax)"),
    ]
}

fn driver_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Drivers, EngineKind::B, None, Some(AstQuery::CallExact("pci_attach")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "pci_attach() call",
          "The old direct PCI API was replaced by the PCI server model in SDP 8.0.",
          "Connect via pci_server_connect(), enumerate with pci_device_find(), claim with pci_device_attach().",
          "pci_attach(handle, ...)", "pci_device_attach(...)"),
        p(2, C::Drivers, EngineKind::B, None, Some(AstQuery::CallExact("pci_attach_device")),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "pci_attach_device() call",
          "pci_attach_device() does not exist in the SDP 8.0 PCI server model.",
          "Use pci_server_connect()/pci_device_find()/pci_device_attach().",
          "pci_attach_device(...)", "pci_device_attach(...)"),
        p(3, C::Drivers, EngineKind::B, None, Some(AstQuery::IncludeAnyOf(&["hw/pci.h", "hw/pci_devices.h"])),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "Old PCI header paths (hw/pci.h, hw/pci_devices.h)",
          "These header paths changed in SDP 8.0.",
          "Use the SDP 8.0 PCI server header paths from the PCI driver development guide.",
          "#include <hw/pci.h>", "SDP 8.0 PCI server headers"),
        p(4, C::Drivers, EngineKind::B, None, Some(AstQuery::CallPrefixAnyOf(&["pci_read_config", "pci_write_config"])),
          MatchScope::Any, SRC_HDR, None, Severity::Breaking, Confidence::High,
          "pci_read/write_config* direct config access",
          "Direct config-space access via these functions is replaced by the PCI server API.",
          "Use the PCI server model's equivalent config access calls.",
          "pci_read_config32(...)", "pci-server config read API"),
        p(5, C::Drivers, EngineKind::A, Some(r"\bdevnp-[\w.-]+"), None,
          MatchScope::Any, &[FileClass::Source, FileClass::Header, FileClass::BuildSystem],
          None, Severity::Breaking, Confidence::Medium,
          "devnp-* reference in source/CMake logic",
          "Driver build infrastructure tied to the old network driver model will not apply to io-sock.",
          "Rework the reference for the io-sock driver model (see MIGRATE-NET-002).",
          "devnp-e1000.so (in CMake)", "io-sock driver selection"),
        p(6, C::Drivers, EngineKind::B, None, Some(AstQuery::CallExact("pci_server_lookup_next")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "pci_server_lookup_next() old lookup API",
          "Changed between SDP 7.1 and 8.0 iterations of the PCI server model.",
          "Verify against the SDP 8.0 PCI server API and update the enumeration loop.",
          "pci_server_lookup_next(idx)", "SDP 8.0 enumeration API"),
    ]
}

fn misc_patterns() -> Vec<Pattern> {
    use Category as C;
    vec![
        p(1, C::Misc, EngineKind::B, None, Some(AstQuery::MmapLegacyFlags),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "mmap() with MAP_NOSYNC/MAP_LAZY flags",
          "Flag availability and behavior changed in SDP 8.0; verify at runtime.",
          "Review the mmap flags against SDP 8.0 documentation.",
          "mmap(..., MAP_SHARED | MAP_NOSYNC, ...)", "reviewed mmap flags"),
        p(2, C::Misc, EngineKind::B, None, Some(AstQuery::CallExact("ClockCycles")),
          MatchScope::Any, SRC_HDR, None, Severity::Info, Confidence::High,
          "ClockCycles() without syspage cycles_per_sec scaling",
          "The ClockCycles-to-wall-clock relationship is hardware-dependent in SDP 8.0.",
          "Calibrate via SYSPAGE_ENTRY(qtime)->cycles_per_sec in the same translation unit.",
          "ClockCycles() / CLOCKS_PER_SEC", "ClockCycles() scaled by qtime cycles_per_sec"),
        p(3, C::Misc, EngineKind::B, None, Some(AstQuery::CallArgToken("ThreadCtl", "_NTO_TCTL_IO_PRIV")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "ThreadCtl(_NTO_TCTL_IO_PRIV) request",
          "I/O privilege behavior changed under SDP 8.0's enhanced security model.",
          "Applications may require updated process capabilities in the image buildfile's ability declarations.",
          "ThreadCtl(_NTO_TCTL_IO_PRIV, MAGIC)", "capability-declared I/O privilege"),
        p(4, C::Misc, EngineKind::B, None, Some(AstQuery::CallArgToken("ChannelCreate", "_NTO_CHF_FIXED_PRIORITY")),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "ChannelCreate() with _NTO_CHF_FIXED_PRIORITY",
          "Semantics of this flag changed in SDP 8.0 scheduler interaction.",
          "Review fixed-priority channel usage against SDP 8.0 scheduler semantics.",
          "ChannelCreate(_NTO_CHF_FIXED_PRIORITY)", "reviewed channel flags"),
        p(5, C::Misc, EngineKind::B, None, Some(AstQuery::CallAnyOf(&["name_open", "name_close", "name_attach"])),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "GNS name_open/name_close/name_attach use",
          "GNS availability and routing behavior changed in SDP 8.0.",
          "Verify name visibility across the system under SDP 8.0 configuration; consider explicit channels.",
          "name_attach(NULL, \"svc\", 0)", "reviewed GNS usage"),
        p(6, C::Misc, EngineKind::A, Some(r"/(?:usr/bin/qconn|bin/io-pkt[\w.-]*|boot/sys/procnto[\w.-]*)"), None,
          MatchScope::StringLiteral, &[FileClass::Source, FileClass::Header, FileClass::Script],
          None, Severity::Warning, Confidence::Low,
          "Hardcoded legacy QNX utility absolute path",
          "These paths moved between SDP 7.x and 8.0 and will produce ENOENT at runtime.",
          "Resolve utilities via PATH or SDP 8.0 locations instead of hardcoded legacy paths.",
          "\"/boot/sys/procnto\"", "procnto-smp-instr (via image/startup config)"),
        p(7, C::Misc, EngineKind::B, None, Some(AstQuery::CallAnyOf(&["spawn", "spawnl"])),
          MatchScope::Any, SRC_HDR, None, Severity::Warning, Confidence::High,
          "QNX spawn()/spawnl() variants",
          "Argument/flag semantics changed in SDP 8.0.",
          "Prefer posix_spawn(), whose behavior is better documented for SDP 8.0.",
          "spawnl(...)", "posix_spawn(...)"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::ScannedFile;
    use crate::engine_a::EngineA;
    use crate::engine_b::{AstEngine, PureRustAstEngine};
    use crate::regions::RegionMap;
    use std::collections::HashSet;

    fn scanned(class: FileClass, text: &str) -> ScannedFile {
        let mut starts = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push((i + 1) as u32);
            }
        }
        if starts.len() > 1 && *starts.last().unwrap() as usize == text.len() {
            starts.pop();
        }
        ScannedFile {
            rel_path: "sample".into(),
            abs_path: "sample".into(),
            class,
            text: text.into(),
            line_starts: starts,
        }
    }

    fn fires(class: FileClass, text: &str, pattern_id: &str) -> bool {
        let file = scanned(class, text);
        let regions = RegionMap::classify(&file.text);
        let pats = all_patterns();
        let engine_a = EngineA::new(&pats).unwrap();
        let engine_b = PureRustAstEngine::new(&pats);
        engine_a
            .scan_file(&file, &regions, false)
            .iter()
            .chain(engine_b.scan(&file, &regions).iter())
            .any(|f| f.pattern_id == pattern_id)
    }

    /// One §6.3-derived firing sample per pattern. The table must
    /// cover the whole database exactly (asserted below).
    const SAMPLES: &[(&str, FileClass, &str)] = &[
        ("MIGRATE-NET-001", FileClass::QnxBuildfile, "io-pkt -ptcpip &\n"),
        ("MIGRATE-NET-002", FileClass::QnxBuildfile, "devnp-e1000.so\n"),
        ("MIGRATE-NET-003", FileClass::Source, "#include <io-pkt/nw_ddk.h>\n"),
        ("MIGRATE-NET-004", FileClass::Script, "io-net &\n"),
        ("MIGRATE-NET-005", FileClass::Source, "int f(void){ npt_register(0); }\n"),
        ("MIGRATE-NET-006", FileClass::Script, "mount -t io-pkt /dev/io-net\n"),
        ("MIGRATE-NET-007", FileClass::Script, "io-pkt &\nifconfig en0 up\n"),
        ("MIGRATE-INT-001", FileClass::Source, "void f(void){ InterruptAttach(1, h, 0, 0, 0); }\n"),
        ("MIGRATE-INT-002", FileClass::Source, "void f(void){ InterruptAttach(1, h, 0, 0, 0); SIGEV_INTR(&ev); }\n"),
        ("MIGRATE-INT-003", FileClass::Source, "void f(void){ InterruptAttach(1, h, 0, 0, 0); InterruptWait(); }\n"),
        ("MIGRATE-INT-004", FileClass::Source, "void f(void){ SIGEV_INTR(&ev); }\n"),
        ("MIGRATE-INT-005", FileClass::Source, "void f(void){ InterruptAttachArray(cfg, h); }\n"),
        ("MIGRATE-QNET-001", FileClass::Source, "#include <sys/qnet.h>\n"),
        ("MIGRATE-QNET-002", FileClass::Source, "void f(void){ QnetPathResolve(0, 0); }\n"),
        ("MIGRATE-QNET-003", FileClass::Source, "char *p = \"/net/node0/dev/ser1\";\n"),
        ("MIGRATE-QNET-004", FileClass::Source, "int x = ND_LOCAL_NODE;\n"),
        ("MIGRATE-QNET-005", FileClass::Source, "void f(void){ netmgr_node_attach(0); }\n"),
        ("MIGRATE-QNET-006", FileClass::QnxBuildfile, "npm-qnet &\n"),
        ("MIGRATE-UTIL-001", FileClass::Script, "qtalk -m /dev/ser1\n"),
        ("MIGRATE-UTIL-002", FileClass::Script, "qconn 8000\n"),
        ("MIGRATE-UTIL-003", FileClass::QnxBuildfile, "devi-hirun kbd &\n"),
        ("MIGRATE-UTIL-004", FileClass::QnxBuildfile, "io-hid &\n"),
        ("MIGRATE-UTIL-005", FileClass::QnxBuildfile, "io-blk &\n"),
        ("MIGRATE-UTIL-006", FileClass::Script, "pidin -p\n"),
        ("MIGRATE-LIBC-001", FileClass::Script, "export LD_PRELOAD=libc.so.5\n"),
        ("MIGRATE-LIBC-002", FileClass::Source, "char *p = \"ldqnx.so.2\";\n"),
        ("MIGRATE-LIBC-003", FileClass::Source, "#if __LIBC_MINOR__ <= 5\nint x;\n#endif\n"),
        ("MIGRATE-LIBC-004", FileClass::BuildSystem, "target_link_libraries(demo -lc)\n"),
        ("MIGRATE-LIBC-005", FileClass::Source, "void *h = dlopen(\"libc.so.5\", 1);\n"),
        ("MIGRATE-PROC-001", FileClass::QnxBuildfile, "procnto &\n"),
        ("MIGRATE-PROC-002", FileClass::QnxBuildfile, "procnto-smp &\n"),
        ("MIGRATE-PROC-003", FileClass::Source, "qtime_t *q = _SYSPAGE_ENTRY(qtime);\n"),
        ("MIGRATE-PROC-004", FileClass::Source, "int f(void){ return POSIX_SPAWN_SETSCHEDULER; }\n"),
        ("MIGRATE-PROC-005", FileClass::Source, "int f(void){ return sysconf(_SC_NPROCESSORS_ONLN) == 1; }\n"),
        ("MIGRATE-PROC-006", FileClass::Source, "int f(void){ return ThreadCtl(_NTO_TCTL_RUNMASK, 0x3); }\n"),
        ("MIGRATE-LOG-001", FileClass::Source, "#include <sys/slog.h>\n"),
        ("MIGRATE-LOG-002", FileClass::Source, "void f(void){ slogf(1, \"x\"); }\n"),
        ("MIGRATE-LOG-003", FileClass::Source, "void f(void){ syslog(6, \"y\"); }\n"),
        ("MIGRATE-LOG-004", FileClass::Source, "int sev = SLOG_INFO;\n"),
        ("MIGRATE-LOG-005", FileClass::Source, "void f(void){ slog_init(); }\n"),
        ("MIGRATE-LOG-006", FileClass::QnxBuildfile, "slogger &\n"),
        ("MIGRATE-LOG-007", FileClass::Source, "int c = _SLOG_SETCODE(1, 2);\n"),
        ("MIGRATE-LOG-008", FileClass::Source, "#include <sys/slogcodes.h>\n"),
        ("MIGRATE-AUD-001", FileClass::BuildSystem, "# deva-ctrl-ac97.so\n"),
        ("MIGRATE-AUD-002", FileClass::Source, "#include <ado_dma.h>\n"),
        ("MIGRATE-AUD-003", FileClass::BuildSystem, "io-audio dev=1 rate=48000\n"),
        ("MIGRATE-DRV-001", FileClass::Source, "void f(void){ pci_attach(1); }\n"),
        ("MIGRATE-DRV-002", FileClass::Source, "void f(void){ pci_attach_device(1); }\n"),
        ("MIGRATE-DRV-003", FileClass::Source, "#include <hw/pci.h>\n"),
        ("MIGRATE-DRV-004", FileClass::Source, "void f(void){ pci_read_config32(0); }\n"),
        ("MIGRATE-DRV-005", FileClass::BuildSystem, "# devnp-e1000.so\n"),
        ("MIGRATE-DRV-006", FileClass::Source, "void f(void){ pci_server_lookup_next(0); }\n"),
        ("MIGRATE-MISC-001", FileClass::Source, "void *m = mmap(0, 9, 3, MAP_SHARED | MAP_NOSYNC, -1, 0);\n"),
        ("MIGRATE-MISC-002", FileClass::Source, "unsigned long long f(void){ return ClockCycles(); }\n"),
        ("MIGRATE-MISC-003", FileClass::Source, "int f(void){ return ThreadCtl(_NTO_TCTL_IO_PRIV, 0); }\n"),
        ("MIGRATE-MISC-004", FileClass::Source, "int f(void){ return ChannelCreate(_NTO_CHF_FIXED_PRIORITY); }\n"),
        ("MIGRATE-MISC-005", FileClass::Source, "int f(void){ return name_attach(NULL, \"svc\", 0); }\n"),
        ("MIGRATE-MISC-006", FileClass::Source, "char *p = \"/boot/sys/procnto\";\n"),
        ("MIGRATE-MISC-007", FileClass::Source, "void f(void){ spawnl(0, \"x\", 0); }\n"),
    ];

    #[test]
    fn every_pattern_fires_on_its_spec_sample() {
        let pats = all_patterns();
        let sample_ids: HashSet<&str> = SAMPLES.iter().map(|(id, _, _)| *id).collect();
        let db_ids: HashSet<&str> = pats.iter().map(|p| p.id).collect();
        assert_eq!(sample_ids, db_ids, "sample table must cover every pattern exactly");
        for (id, class, text) in SAMPLES {
            assert!(
                fires(*class, text, id),
                "{id} did not fire on its spec sample (class {class:?}): {text:?}"
            );
        }
    }

    #[test]
    fn benign_corpus_produces_no_findings() {
        let pats = all_patterns();
        let engine_a = EngineA::new(&pats).unwrap();
        let engine_b = PureRustAstEngine::new(&pats);
        let benign: [(FileClass, &str); 3] = [
            (
                FileClass::Source,
                "#include <sys/slog2.h>\n#include <stdio.h>\nint main(void){ printf(\"hi\"); return 0; }\n",
            ),
            (
                FileClass::QnxBuildfile,
                "procnto-smp-instr &\nio-sock &\nslogger2 &\n",
            ),
            (FileClass::Script, "#!/bin/sh\npidin\nls /dev\n"),
        ];
        for (class, text) in benign {
            let file = scanned(class, text);
            let regions = RegionMap::classify(&file.text);
            let a = engine_a.scan_file(&file, &regions, false);
            let b = engine_b.scan(&file, &regions);
            assert!(a.is_empty(), "Engine A false positives on benign {class:?}: {a:?}");
            assert!(b.is_empty(), "Engine B false positives on benign {class:?}: {b:?}");
        }
    }

    #[test]
    fn pattern_counts_meet_dod_minimums() {
        let pats = all_patterns();
        assert_eq!(pats.len(), 59, "spec §6.3 lists exactly 59 patterns");
        for cat in Category::ALL {
            let n = pats.iter().filter(|p| p.category == cat).count();
            let min = match cat {
                Category::Net | Category::Interrupt | Category::Logging | Category::Drivers => 5,
                _ => 3,
            };
            assert!(n >= min, "{cat:?} has {n} patterns, minimum {min}");
        }
    }

    #[test]
    fn pattern_ids_unique_and_well_formed() {
        let pats = all_patterns();
        let mut seen = HashSet::new();
        for p in &pats {
            assert!(seen.insert(p.id), "duplicate pattern id {}", p.id);
            let expected = format!("MIGRATE-{}-{:03}", p.category.code(), p.num);
            assert_eq!(p.id, expected, "id_for mismatch for {}", p.id);
            assert!(
                !p.short_description.is_empty()
                    && !p.impact_statement.is_empty()
                    && !p.replacement_strategy.is_empty(),
                "{} missing human-facing text",
                p.id
            );
            // Every pattern must be runnable by at least one engine.
            assert!(
                p.regex.is_some() || p.ast_query.is_some(),
                "{} has no match specification",
                p.id
            );
            if p.deprecated_since.is_some() {
                let _ = p.deprecated_since;
            }
        }
    }
}
