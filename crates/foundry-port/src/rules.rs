//! Stage 7 — the 37-rule database and matcher (§5.9).
//!
//! Each rule is data: message patterns (regexes with named
//! captures), a fix action (or a shim-mode variant per §5.10.7), a
//! confidence rating, cascade metadata, and an upstream-friendliness
//! flag. The matcher (§5.9.3) runs diagnostics through message
//! matching, context filtering (file patterns, already-guarded
//! checks, already-fixed probes), confidence ranking, and cascade
//! suppression, producing an ordered fix plan for Stage 8.
//!
//! Rules 23 and 24 are context-driven rather than message-driven:
//! they fire when the diagnostic's file shows the pattern
//! (`_GNU_SOURCE` without `_QNX_SOURCE`; `__linux__` blocks with no
//! `__QNX__` branch) regardless of the exact error text.

use std::collections::HashMap;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::diagnostics::PortDiagnostic;
use crate::state::FixStrategy;

/// Rule-database version (§5.15.1), stamped into state and every
/// porting report. Bump when patterns/actions change so reports
/// stay reproducible against the database that produced them.
pub const RULE_DB_VERSION: &str = "1.0.0";

/// Rule category (§5.9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleCategory {
    /// Rules 1–4, 36.
    Linker,
    /// Rules 5–12, 25–29.
    Header,
    /// Rules 13–19, 30–35.
    Api,
    /// Rules 20–22.
    Sockopt,
    /// Rules 23–24.
    Define,
    /// Rule 37.
    BuildSystem,
}

/// How reliable a rule's fix is (§5.9.3 step 3 ranking).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    /// Almost always correct.
    Low,
    /// Usually correct.
    Medium,
    /// Almost always correct — top rank.
    High,
}

/// Compound call replacements the patcher knows how to generate (§5.10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallReplacement {
    /// `accept4` → `accept` + `fcntl` flag application.
    Accept4,
    /// `pipe2` → `pipe` + `fcntl` on both ends.
    Pipe2,
    /// `getrandom` → `/dev/urandom` read loop (patch mode).
    Getrandom,
    /// `sendfile` → `read`/`write` loop.
    Sendfile,
    /// `memfd_create` → `mkstemp`+`unlink` anonymous-fd pattern.
    MemfdCreate,
    /// `sched_setaffinity` → `ThreadCtl(_NTO_TCTL_RUNMASK, …)`.
    SchedSetAffinity,
    /// `pthread_setname_np` 3-arg → guarded 2-arg form.
    PthreadSetnameNp,
    /// `open(…, O_TMPFILE, …)` → `mkstemp` pattern.
    OpenTmpfile,
}

/// A generic fix the Stage 8 engine interprets (§5.9.1 fix types,
/// collapsed onto the operations the patcher implements).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FixAction {
    /// `linker-flag-add`: inject a flag into the link line.
    AddLinkFlag(String),
    /// `linker-flag-remove`: strip a flag from the link line.
    RemoveLinkFlag(String),
    /// `cmake-flag-strip` cluster removal (rule 36).
    StripLinkFlags(Vec<String>),
    /// `cmake-inject`: ensure the QNX toolchain file is used (37).
    ToolchainInject,
    /// `header-replace`: swap one include for another.
    ReplaceInclude {
        /// Header being replaced (e.g. `sys/epoll.h`).
        from: String,
        /// Replacement header (e.g. `qnxcompat/epoll.h`).
        to: String,
    },
    /// `header-guard`: wrap an include in a platform guard.
    GuardInclude {
        /// Guard macro, e.g. `__linux__` → `#ifdef __linux__`.
        guard: String,
        /// Specific header to guard; filled from captures when `None`
        /// (rule 25's generic `linux/*.h`).
        header: Option<String>,
    },
    /// Guard an include and every call site of a function (§5.9.2
    /// rules 8/10): the include (when `header` names one present in
    /// the file) and each call statement get the guard.
    GuardIncludeAndCalls {
        /// Function whose call sites are guarded.
        function: String,
        /// Guard macro for include and calls.
        guard: String,
    },
    /// `api-shim`: add a libqnxcompat include (shim mode, §5.10.7).
    AddShimInclude {
        /// e.g. `qnxcompat/epoll.h`.
        header: String,
    },
    /// `define-add` behind an `#ifndef` guard.
    InsertDefineGuard {
        /// Macro defined by the guard.
        name: String,
        /// Replacement value.
        value: String,
    },
    /// `define-add` before the first include (rule 23).
    InsertDefineBeforeIncludes {
        /// Macro to define (no value).
        name: String,
    },
    /// `define-guard`: add an `#elif defined(__QNX__)` branch (24).
    AddElifQnxBranch,
    /// `sockopt-guard`: wrap the offending statement (20–22, 32).
    WrapStatement {
        /// Guard macro, e.g. `TCP_FASTOPEN` → `#ifdef TCP_FASTOPEN`.
        guard: String,
    },
    /// Guard every call site of a function; with `else_zero`, the
    /// `#else` branch repeats the statement with the call replaced
    /// by `0` (rule 31).
    GuardCallSites {
        /// Function to guard.
        function: String,
        /// Guard macro.
        guard: String,
        /// Emit `#else` with the call replaced by `0`.
        else_zero: bool,
    },
    /// `api-replace`: compound call-site replacement (§5.10.4).
    ReplaceCall {
        /// Which call transformation to generate.
        kind: CallReplacement,
    },
    /// Guard an include and append no-op stub definitions (rule 30).
    InsertStubs {
        /// Guard macro for the include.
        guard: String,
        /// Header whose include is guarded.
        header: String,
        /// Stub source lines appended after the include.
        stubs: Vec<String>,
    },
    /// No automatic fix: record manual guidance (§5.9.3 step 6).
    Manual {
        /// What a human should do instead.
        guidance: String,
    },
}

impl FixAction {
    /// Pass rank for fix-plan ordering (§5.9.3 step 5): file-level
    /// operations first, call-site operations last, build-system
    /// (link) operations handled outside source files.
    pub fn pass_rank(&self) -> u8 {
        match self {
            FixAction::InsertDefineBeforeIncludes { .. } | FixAction::AddShimInclude { .. } => 0,
            FixAction::ReplaceInclude { .. }
            | FixAction::GuardInclude { .. }
            | FixAction::InsertDefineGuard { .. }
            | FixAction::AddElifQnxBranch
            | FixAction::InsertStubs { .. } => 1,
            FixAction::GuardIncludeAndCalls { .. } => 2,
            FixAction::WrapStatement { .. } | FixAction::GuardCallSites { .. } => 3,
            FixAction::ReplaceCall { .. } => 4,
            FixAction::AddLinkFlag(_)
            | FixAction::RemoveLinkFlag(_)
            | FixAction::StripLinkFlags(_)
            | FixAction::ToolchainInject
            | FixAction::Manual { .. } => 5,
        }
    }

    /// True for build-system (link) actions handled outside source files.
    pub fn is_link_action(&self) -> bool {
        matches!(
            self,
            FixAction::AddLinkFlag(_)
                | FixAction::RemoveLinkFlag(_)
                | FixAction::StripLinkFlags(_)
                | FixAction::ToolchainInject
        )
    }
}

/// One rule from the database (§5.9.1).
#[derive(Debug, Clone)]
pub struct Rule {
    /// Rule id 1–37 (§5.9.2).
    pub id: u8,
    /// Short catalog name (§5.9.2 heading), for reports/PR text.
    pub name: &'static str,
    /// One-line description: the error and the QNX rationale (§5.9.2).
    pub description: &'static str,
    /// Rules this one must never be applied alongside (§5.15.4
    /// explicit conflicts). No pairs are specified in §5.9.2 today;
    /// the matcher enforces the field regardless.
    pub conflicts_with: &'static [u8],
    /// Category.
    pub category: RuleCategory,
    /// Reliability rating.
    pub confidence: Confidence,
    /// True when fixing this likely resolves other diagnostics too.
    pub cascade_root: bool,
    /// Symbols whose diagnostics this rule's fix likely resolves
    /// (cascade suppression, §5.9.3 step 4).
    pub cascade_symbols: &'static [&'static str],
    /// Whether the fix is safe to upstream (no Linux breakage).
    pub upstream_friendly: bool,
    /// Message patterns with named captures.
    pub patterns: Vec<Regex>,
    /// Patch-mode fix.
    pub patch: FixAction,
    /// Shim-mode fix when it differs from patch mode (§5.10.7).
    pub shim: Option<FixAction>,
}

impl Rule {
    /// The action for the active strategy (§5.10.7 mixing: rules
    /// without a shim variant always use their patch action).
    pub fn action_for(&self, strategy: FixStrategy) -> &FixAction {
        match strategy {
            FixStrategy::Shim => self.shim.as_ref().unwrap_or(&self.patch),
            FixStrategy::Patch => &self.patch,
        }
    }
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("rule pattern must compile")
}

/// The full 37-rule database (§5.9.2). Patterns are compiled per
/// call — the matcher runs once per iteration, so this is cheap and
/// keeps the database plain data.
pub fn all_rules() -> Vec<Rule> {
    use Confidence::{High, Low, Medium};
    use RuleCategory::*;
    let rules: Vec<Rule> = vec![
        // ---- Linker rules (1–4, 36) ----
        Rule {
            id: 1,
            name: "Add -lsocket",
            description: "Socket APIs live in libsocket on QNX, not libc; link -lsocket so socket/connect/bind/listen/accept resolve.",
            conflicts_with: &[],
            category: Linker,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"undefined reference to [`']?(?P<symbol>socket|connect|bind|listen|accept|accept4|send|recv|sendto|recvfrom|getaddrinfo|gethostbyname|shutdown)")],
            patch: FixAction::AddLinkFlag("-lsocket".into()),
            shim: None,
        },
        Rule {
            id: 2,
            name: "Remove -lpthread",
            description: "Pthreads are built into QNX libc; qcc rejects -lpthread as unnecessary.",
            conflicts_with: &[],
            category: Linker,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"library ['`]pthread['`] is unnecessary"),
                re(r"-lpthread[^\n]*(not found|No such file)"),
            ],
            patch: FixAction::RemoveLinkFlag("-lpthread".into()),
            shim: None,
        },
        Rule {
            id: 3,
            name: "Remove -lrt",
            description: "POSIX realtime extensions are part of QNX libc; -lrt is unnecessary.",
            conflicts_with: &[],
            category: Linker,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"library ['`]rt['`] is unnecessary"),
                re(r"-lrt[^\n]*(not found|No such file)"),
            ],
            patch: FixAction::RemoveLinkFlag("-lrt".into()),
            shim: None,
        },
        Rule {
            id: 4,
            name: "Remove -ldl",
            description: "Dynamic linking is part of QNX libc; -ldl is unnecessary.",
            conflicts_with: &[],
            category: Linker,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"library ['`]dl['`] is unnecessary"),
                re(r"-ldl[^\n]*(not found|No such file)"),
            ],
            patch: FixAction::RemoveLinkFlag("-ldl".into()),
            shim: None,
        },
        Rule {
            id: 36,
            name: "Strip libraries from pkg-config/CMake",
            description: "Strip -lpthread/-lrt/-ldl injected via pkg-config or find_package(Threads); they do not exist as separate QNX libraries.",
            conflicts_with: &[],
            category: Linker,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<flags>-lpthread\s+-l(rt|dl)|-lrt\s+-lpthread)")],
            patch: FixAction::StripLinkFlags(vec![
                "-lpthread".into(),
                "-lrt".into(),
                "-ldl".into(),
            ]),
            shim: None,
        },
        // ---- Header rules (5–12, 25–29) ----
        Rule {
            id: 5,
            name: "epoll.h",
            description: "sys/epoll.h does not exist on QNX; use the libqnxcompat epoll implementation.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: true,
            cascade_symbols: &[
                "EPOLLIN", "EPOLLOUT", "EPOLLERR", "EPOLLHUP", "EPOLLONESHOT",
                "epoll_create", "epoll_create1", "epoll_ctl", "epoll_wait", "epoll_pwait",
            ],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>sys/epoll\.h): No such file or directory")],
            patch: FixAction::ReplaceInclude {
                from: "sys/epoll.h".into(),
                to: "qnxcompat/epoll.h".into(),
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/epoll.h".into(),
            }),
        },
        Rule {
            id: 6,
            name: "eventfd.h",
            description: "sys/eventfd.h does not exist on QNX; use the libqnxcompat eventfd implementation.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: true,
            cascade_symbols: &["EFD_CLOEXEC", "EFD_NONBLOCK", "EFD_SEMAPHORE", "eventfd"],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>sys/eventfd\.h): No such file or directory")],
            patch: FixAction::ReplaceInclude {
                from: "sys/eventfd.h".into(),
                to: "qnxcompat/eventfd.h".into(),
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/eventfd.h".into(),
            }),
        },
        Rule {
            id: 7,
            name: "timerfd.h",
            description: "sys/timerfd.h does not exist on QNX; use the libqnxcompat timerfd implementation.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: true,
            cascade_symbols: &[
                "TFD_NONBLOCK",
                "TFD_CLOEXEC",
                "timerfd_create",
                "timerfd_settime",
                "timerfd_gettime",
            ],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>sys/timerfd\.h): No such file or directory")],
            patch: FixAction::ReplaceInclude {
                from: "sys/timerfd.h".into(),
                to: "qnxcompat/timerfd.h".into(),
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/timerfd.h".into(),
            }),
        },
        Rule {
            id: 8,
            name: "signalfd.h",
            description: "sys/signalfd.h does not exist on QNX; guard the include and call sites out (QNX uses sigwaitinfo).",
            conflicts_with: &[],
            category: Header,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>sys/signalfd\.h): No such file or directory")],
            patch: FixAction::GuardIncludeAndCalls {
                function: "signalfd".into(),
                guard: "__linux__".into(),
            },
            shim: Some(FixAction::Manual {
                guidance: "signalfd has no libqnxcompat equivalent; replace with \
                           sigwaitinfo()-based handling (manual)"
                    .into(),
            }),
        },
        Rule {
            id: 9,
            name: "memfd_create",
            description: "memfd_create is Linux-specific; replace with shm_open/mkstemp patterns or the libqnxcompat memfd implementation.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: true,
            cascade_symbols: &["memfd_create", "MFD_CLOEXEC", "MFD_ALLOW_SEALING"],
            upstream_friendly: false,
            patterns: vec![
                re(r"['\u{2018}]memfd_create['\u{2019}] was not declared"),
                re(r"(?P<header>linux/memfd\.h): No such file or directory"),
            ],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::MemfdCreate,
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/memfd.h".into(),
            }),
        },
        Rule {
            id: 10,
            name: "prctl.h",
            description: "prctl is Linux-specific with no QNX equivalent; guard the include and call sites out on QNX.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>sys/prctl\.h): No such file or directory")],
            patch: FixAction::GuardIncludeAndCalls {
                function: "prctl".into(),
                guard: "__linux__".into(),
            },
            shim: None,
        },
        Rule {
            id: 11,
            name: "sendfile.h",
            description: "sendfile is Linux-specific; replace call sites with a read/write loop.",
            conflicts_with: &[],
            category: Header,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"(?P<header>sys/sendfile\.h): No such file or directory"),
                re(r"['\u{2018}]sendfile['\u{2019}] was not declared"),
            ],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::Sendfile,
            },
            shim: None,
        },
        Rule {
            id: 12,
            name: "linux/futex.h",
            description: "linux/futex.h is Linux-specific; futex synchronization does not exist on QNX.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>linux/futex\.h): No such file or directory")],
            patch: FixAction::GuardInclude {
                guard: "__linux__".into(),
                header: Some("linux/futex.h".into()),
            },
            shim: Some(FixAction::Manual {
                guidance: "replace futex synchronization with POSIX mutex/condvar (manual)"
                    .into(),
            }),
        },
        Rule {
            id: 25,
            name: "linux/*.h includes",
            description: "Linux kernel headers do not exist on QNX; guard linux/*.h includes out.",
            conflicts_with: &[],
            category: Header,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>linux/[^\s:]+\.h): No such file or directory")],
            patch: FixAction::GuardInclude {
                guard: "__linux__".into(),
                header: None, // filled from the `header` capture
            },
            shim: None,
        },
        Rule {
            id: 26,
            name: "elf.h path differences",
            description: "elf.h lives at a different path in the QNX sysroot; include the QNX location.",
            conflicts_with: &[],
            category: Header,
            confidence: Low,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>elf\.h): No such file or directory")],
            patch: FixAction::ReplaceInclude {
                from: "elf.h".into(),
                to: "sys/elf.h".into(),
            },
            shim: None,
        },
        Rule {
            id: 27,
            name: "malloc.h → stdlib.h",
            description: "malloc.h is a glibc header; malloc is declared in stdlib.h on QNX.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>malloc\.h): No such file or directory")],
            patch: FixAction::ReplaceInclude {
                from: "malloc.h".into(),
                to: "stdlib.h".into(),
            },
            shim: None,
        },
        Rule {
            id: 28,
            name: "features.h",
            description: "features.h is glibc-specific; QNX uses _QNX_SOURCE for feature visibility.",
            conflicts_with: &[],
            category: Header,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>features\.h): No such file or directory")],
            patch: FixAction::GuardInclude {
                guard: "__linux__".into(),
                header: Some("features.h".into()),
            },
            shim: None,
        },
        Rule {
            id: 29,
            name: "execinfo.h",
            description: "execinfo.h is glibc-specific; guard it out on QNX.",
            conflicts_with: &[],
            category: Header,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"(?P<header>execinfo\.h): No such file or directory")],
            patch: FixAction::GuardInclude {
                guard: "__linux__".into(),
                header: Some("execinfo.h".into()),
            },
            shim: None,
        },
        // ---- API rules (13–19, 30–35) ----
        Rule {
            id: 13,
            name: "getrandom",
            description: "getrandom is Linux-specific; read from /dev/urandom on QNX.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"['\u{2018}]getrandom['\u{2019}] was not declared"),
                re(r"undefined reference to [`']?getrandom\b"),
            ],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::Getrandom,
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/misc.h".into(),
            }),
        },
        Rule {
            id: 14,
            name: "sched_setaffinity",
            description: "sched_setaffinity is Linux-specific; use ThreadCtl(_NTO_TCTL_RUNMASK) on QNX.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![
                re(r"['\u{2018}]sched_setaffinity['\u{2019}] was not declared"),
                re(r"(?P<header>sched\.h): No such file or directory"),
            ],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::SchedSetAffinity,
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/sched.h".into(),
            }),
        },
        Rule {
            id: 15,
            name: "accept4",
            description: "accept4 is Linux-specific; use accept plus fcntl calls for the flags.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"['\u{2018}]accept4['\u{2019}] was not declared")],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::Accept4,
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/misc.h".into(),
            }),
        },
        Rule {
            id: 16,
            name: "pipe2",
            description: "pipe2 is Linux-specific; use pipe plus fcntl calls for the flags.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"['\u{2018}]pipe2['\u{2019}] was not declared")],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::Pipe2,
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/misc.h".into(),
            }),
        },
        Rule {
            id: 17,
            name: "SOCK_NONBLOCK",
            description: "SOCK_NONBLOCK is Linux-specific; define it away and set O_NONBLOCK with fcntl after socket creation.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]SOCK_NONBLOCK['\u{2019}] was not declared")],
            patch: FixAction::InsertDefineGuard {
                name: "SOCK_NONBLOCK".into(),
                value: "0".into(),
            },
            shim: None,
        },
        Rule {
            id: 18,
            name: "SOCK_CLOEXEC",
            description: "SOCK_CLOEXEC is Linux-specific; define it away and set FD_CLOEXEC with fcntl after socket creation.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]SOCK_CLOEXEC['\u{2019}] was not declared")],
            patch: FixAction::InsertDefineGuard {
                name: "SOCK_CLOEXEC".into(),
                value: "0".into(),
            },
            shim: None,
        },
        Rule {
            id: 19,
            name: "MSG_NOSIGNAL",
            description: "MSG_NOSIGNAL is Linux-specific; define it away and ignore SIGPIPE at startup.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"['\u{2018}]MSG_NOSIGNAL['\u{2019}] was not declared")],
            patch: FixAction::InsertDefineGuard {
                name: "MSG_NOSIGNAL".into(),
                value: "0".into(),
            },
            shim: Some(FixAction::AddShimInclude {
                header: "qnxcompat/misc.h".into(),
            }),
        },
        Rule {
            id: 30,
            name: "inotify",
            description: "sys/inotify.h does not exist on QNX (ionotify is the equivalent); stub or guard the inotify API.",
            conflicts_with: &[],
            category: Api,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: false,
            patterns: vec![re(r"(?P<header>sys/inotify\.h): No such file or directory")],
            patch: FixAction::InsertStubs {
                guard: "__linux__".into(),
                header: "sys/inotify.h".into(),
                stubs: vec![
                    "static inline int inotify_init(void) { return -1; }".into(),
                    "static inline int inotify_init1(int flags) { (void)flags; return -1; }".into(),
                    "static inline int inotify_add_watch(int fd, const char *path, unsigned int mask) { (void)fd; (void)path; (void)mask; return -1; }".into(),
                    "static inline int inotify_rm_watch(int fd, int wd) { (void)fd; (void)wd; return -1; }"
                        .into(),
                ],
            },
            shim: Some(FixAction::Manual {
                guidance: "use QNX ionotify as the inotify equivalent (manual)".into(),
            }),
        },
        Rule {
            id: 31,
            name: "getauxval",
            description: "getauxval is Linux-specific; guard call sites and return 0 on QNX.",
            conflicts_with: &[],
            category: Api,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]getauxval['\u{2019}] was not declared")],
            patch: FixAction::GuardCallSites {
                function: "getauxval".into(),
                guard: "__linux__".into(),
                else_zero: true,
            },
            shim: None,
        },
        Rule {
            id: 32,
            name: "madvise Linux-only flags",
            description: "Linux-only MADV_* flags do not exist on QNX; guard out the madvise calls that use them.",
            conflicts_with: &[],
            category: Api,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]MADV_[A-Z_]+['\u{2019}] was not declared")],
            patch: FixAction::WrapStatement {
                guard: "__linux__".into(),
            },
            shim: None,
        },
        Rule {
            id: 33,
            name: "CLOCK_MONOTONIC_RAW",
            description: "CLOCK_MONOTONIC_RAW is Linux-specific; CLOCK_MONOTONIC is the QNX equivalent.",
            conflicts_with: &[],
            category: Api,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]CLOCK_MONOTONIC_RAW['\u{2019}] was not declared")],
            patch: FixAction::InsertDefineGuard {
                name: "CLOCK_MONOTONIC_RAW".into(),
                value: "CLOCK_MONOTONIC".into(),
            },
            shim: None,
        },
        Rule {
            id: 34,
            name: "pthread_setname_np signature",
            description: "pthread_setname_np takes (thread, name) on QNX; drop the Linux-only extra argument.",
            conflicts_with: &[],
            category: Api,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![
                re(r"pthread_setname_np[^\n]*(too (many|few) arguments|no matching function)"),
                re(r"too (many|few) arguments to function 'pthread_setname_np'"),
                // GCC/Clang under UTF-8 locales quote with Unicode
                // ‘’ “” instead of ASCII ' (§16.1 libuv finding).
                re(r"too (many|few) arguments to function ['\u{2018}\u{201C}]pthread_setname_np['\u{2019}\u{201D}]"),
            ],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::PthreadSetnameNp,
            },
            shim: None,
        },
        Rule {
            id: 35,
            name: "O_TMPFILE",
            description: "O_TMPFILE is Linux-specific; use mkstemp plus unlink on QNX.",
            conflicts_with: &[],
            category: Api,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]O_TMPFILE['\u{2019}] was not declared")],
            patch: FixAction::ReplaceCall {
                kind: CallReplacement::OpenTmpfile,
            },
            shim: None,
        },
        // ---- Define rules (23–24): context-driven, patterns unused ----
        Rule {
            id: 23,
            name: "_GNU_SOURCE without _QNX_SOURCE",
            description: "GNU extensions need _QNX_SOURCE on QNX; define it alongside _GNU_SOURCE.",
            conflicts_with: &[],
            category: Define,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![],
            patch: FixAction::InsertDefineBeforeIncludes {
                name: "_QNX_SOURCE".into(),
            },
            shim: None,
        },
        Rule {
            id: 24,
            name: "Missing __QNX__ platform guard",
            description: "Platform branches handle __linux__ without a QNX branch; add an #elif defined(__QNX__) branch.",
            conflicts_with: &[],
            category: Define,
            confidence: Low,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![],
            patch: FixAction::AddElifQnxBranch,
            shim: None,
        },
        // ---- Sockopt rules (20–22) ----
        Rule {
            id: 20,
            name: "TCP_FASTOPEN",
            description: "TCP_FASTOPEN is Linux-specific; guard out the setsockopt call on QNX.",
            conflicts_with: &[],
            category: Sockopt,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]TCP_FASTOPEN['\u{2019}] was not declared")],
            patch: FixAction::WrapStatement {
                guard: "TCP_FASTOPEN".into(),
            },
            shim: None,
        },
        Rule {
            id: 21,
            name: "TCP_INFO",
            description: "TCP_INFO is Linux-specific; guard out the setsockopt call on QNX.",
            conflicts_with: &[],
            category: Sockopt,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]TCP_INFO['\u{2019}] was not declared")],
            patch: FixAction::WrapStatement {
                guard: "TCP_INFO".into(),
            },
            shim: None,
        },
        Rule {
            id: 22,
            name: "SO_REUSEPORT",
            description: "SO_REUSEPORT is Linux-specific; guard it out (SO_REUSEADDR is the POSIX equivalent).",
            conflicts_with: &[],
            category: Sockopt,
            confidence: High,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![re(r"['\u{2018}]SO_REUSEPORT['\u{2019}] was not declared")],
            patch: FixAction::WrapStatement {
                guard: "SO_REUSEPORT".into(),
            },
            shim: None,
        },
        // ---- Build-system rules (37) ----
        Rule {
            id: 37,
            name: "CMAKE_SYSTEM_NAME not QNX",
            description: "CMake is not configured for QNX; inject the generated toolchain file so CMAKE_SYSTEM_NAME is QNX.",
            conflicts_with: &[],
            category: BuildSystem,
            confidence: Medium,
            cascade_root: false,
            cascade_symbols: &[],
            upstream_friendly: true,
            patterns: vec![
                re(r"Could not find compiler"),
                re(r"Unsupported system"),
                re(r"CMAKE_SYSTEM_NAME[^\n]*(not set|not.*QNX)"),
            ],
            patch: FixAction::ToolchainInject,
            shim: None,
        },
    ];
    debug_assert_eq!(rules.len(), 37, "the §5.9.2 catalog has 37 rules");
    rules
}

/// One matched rule-to-diagnostic pair with its fix (§5.9.3 step 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixPlanItem {
    /// Rule that matched.
    pub rule_id: u32,
    /// Diagnostic this item fixes (identity hash, §5.8.2).
    pub diagnostic_id: u64,
    /// File the fix applies to (repo-relative; `<linker>` for link fixes).
    pub file: String,
    /// 1-based line of the diagnostic (0 for linker).
    pub line: u32,
    /// Resolved action for the active strategy.
    pub action: FixAction,
    /// Named captures from the winning pattern.
    pub captures: HashMap<String, String>,
}

/// The Stage 7 output: ordered fix plan + what remains manual.
#[derive(Debug, Clone, Default)]
pub struct FixPlan {
    /// Ordered fix items (§5.9.3 step 5).
    pub items: Vec<FixPlanItem>,
    /// Diagnostics no rule matched (§5.9.3 step 6).
    pub unresolved: Vec<PortDiagnostic>,
    /// Diagnostic ids suppressed as cascade fallout this iteration.
    pub suppressed: Vec<u64>,
    /// Diagnostic ids suppressed because they sit inside a
    /// `__linux__`-only preprocessor branch (§12.4 IT-PORT-010):
    /// that code does not compile on QNX, and rewriting the Linux
    /// branch of a dual-platform file is unsafe. Neither fixed nor
    /// unresolved; also present in `suppressed`.
    pub suppressed_by_guard: Vec<u64>,
    /// Rule ids dropped by explicit-conflict resolution (§5.15.4).
    pub conflicts_dropped: Vec<u32>,
}

/// Explicit-conflict resolution (§5.15.4): when two planned items'
/// rules conflict, the lower-confidence one is dropped this
/// iteration (tie: the higher rule id). Returns the dropped rule
/// ids; `items` is filtered in place.
fn resolve_conflicts(items: &mut Vec<FixPlanItem>, rules: &[Rule]) -> Vec<u32> {
    let by_id: HashMap<u32, &Rule> = rules.iter().map(|r| (u32::from(r.id), r)).collect();
    let conflicts = |a: u32, b: u32| -> bool {
        by_id.get(&a).is_some_and(|r| r.conflicts_with.contains(&u8::try_from(b).unwrap_or(0)))
            || by_id.get(&b).is_some_and(|r| r.conflicts_with.contains(&u8::try_from(a).unwrap_or(0)))
    };
    let rank = |item: &FixPlanItem| -> (Confidence, std::cmp::Reverse<u32>) {
        let confidence = by_id
            .get(&item.rule_id)
            .map(|r| r.confidence)
            .unwrap_or(Confidence::Low);
        (confidence, std::cmp::Reverse(item.rule_id))
    };
    let mut kept: Vec<FixPlanItem> = Vec::new();
    let mut dropped: Vec<u32> = Vec::new();
    for item in items.drain(..) {
        if let Some(pos) = kept.iter().position(|k| conflicts(k.rule_id, item.rule_id)) {
            if rank(&item) > rank(&kept[pos]) {
                dropped.push(kept[pos].rule_id);
                kept[pos] = item;
            } else {
                dropped.push(item.rule_id);
            }
        } else {
            kept.push(item);
        }
    }
    *items = kept;
    dropped
}

/// Matches diagnostics against the rule database (§5.9.3).
///
/// `repo` is the clone root; file texts are read for context checks
/// (already-fixed probes, rules 23/24). Diagnostics should arrive in
/// priority order (§5.8.5); the plan preserves cascade roots first.
/// Cross-iteration cache of per-diagnostic winners (§5.16.2):
/// keyed by (diagnostic id, file content hash, strategy). Only
/// the message-match step is cached; probes, cascade suppression,
/// conflict resolution, and ordering are recomputed every call
/// (they depend on the whole diagnostic set / current files).
/// Cached per-diagnostic winner: `(rule_id, captures)`.
type CachedWinner = (u32, HashMap<String, String>);

#[derive(Debug, Default)]
pub struct MatchCache {
    map: HashMap<(u64, u64, u8), Option<CachedWinner>>,
}

fn strategy_key(strategy: FixStrategy) -> u8 {
    match strategy {
        FixStrategy::Patch => 0,
        FixStrategy::Shim => 1,
    }
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Per-line flags: `true` when the line sits in a
/// `__linux__`-only preprocessor branch — the first branch of
/// `#ifdef __linux__` / `#if defined(__linux__)`, a linux `#elif`,
/// or the `#else` of `#ifndef __linux__`. Feature guards
/// (`#if defined(HAVE_EPOLL)` etc.) are not linux-only: fixes
/// still apply inside them. Index 0 is a dummy (lines are 1-based).
/// Extracts the first quoted symbol from a diagnostic message
/// (`'MADV_HUGEPAGE' was not declared…`, also ‘’/“” quoted).
fn extract_quoted_symbol(message: &str) -> Option<String> {
    let open = message.find(['\'', '\u{2018}', '\u{201C}', '"'])?;
    let rest = &message[open + message[open..].chars().next().unwrap().len_utf8()..];
    let close = rest.find(['\'', '\u{2019}', '\u{201D}', '"'])?;
    let sym = &rest[..close];
    if sym.is_empty() || sym.len() > 128 {
        return None;
    }
    Some(sym.to_string())
}

fn linux_guarded_lines(text: &str) -> Vec<bool> {
    fn cond_is_linux(expr: &str) -> bool {
        expr.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|t| t == "__linux__" || t == "__linux")
    }
    struct Frame {
        linux_branch: Option<usize>,
        branch: usize,
    }
    let mut out: Vec<bool> = vec![false];
    let mut stack: Vec<Frame> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim();
            let mut words = rest.splitn(2, char::is_whitespace);
            let kw = words.next().unwrap_or("");
            let arg = words.next().unwrap_or("").trim();
            match kw {
                "ifdef" | "if" => {
                    stack.push(Frame {
                        linux_branch: cond_is_linux(arg).then_some(0),
                        branch: 0,
                    });
                    out.push(false);
                    continue;
                }
                "ifndef" => {
                    stack.push(Frame {
                        linux_branch: cond_is_linux(arg).then_some(usize::MAX),
                        branch: 0,
                    });
                    out.push(false);
                    continue;
                }
                "elif" => {
                    if let Some(f) = stack.last_mut() {
                        f.branch += 1;
                        if f.linux_branch.is_none() && cond_is_linux(arg) {
                            f.linux_branch = Some(f.branch);
                        }
                    }
                    out.push(false);
                    continue;
                }
                "else" => {
                    if let Some(f) = stack.last_mut() {
                        f.branch = usize::MAX;
                    }
                    out.push(false);
                    continue;
                }
                "endif" => {
                    stack.pop();
                    out.push(false);
                    continue;
                }
                // #include / #define / #pragma etc. are content
                // lines for guard purposes: fall through.
                _ => {}
            }
        }
        let guarded = stack.iter().any(|f| f.linux_branch == Some(f.branch));
        out.push(guarded);
    }
    out
}

/// Lines inside a non-QNX branch — the first branch of
/// `#ifndef __QNX__` / `#if !defined(__QNX__)`, or an `#elif` whose
/// condition is itself a `!defined(__QNX__)` test — are exempt
/// from all rules (spec 16.4.2): that code never compiles on QNX,
/// so "fixing" it would only churn already-guarded sources. The
/// `#else` of such a frame is the QNX branch and is NOT exempt.
/// Index 0 is a dummy (lines are 1-based), mirroring
/// `linux_guarded_lines`.
fn qnx_exempt_lines(text: &str) -> Vec<bool> {
    fn mentions_qnx(expr: &str) -> bool {
        expr.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|t| t == "__QNX__")
    }
    fn cond_is_non_qnx(expr: &str) -> bool {
        // `!defined(__QNX__)` / `!__QNX__` with whitespace removed.
        let squashed: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
        squashed.contains("!defined(__QNX__)") || squashed.contains("!__QNX__")
    }
    struct Frame {
        exempt_branch: Option<usize>,
        branch: usize,
    }
    let mut out: Vec<bool> = vec![false];
    let mut stack: Vec<Frame> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let rest = rest.trim();
            let mut words = rest.splitn(2, char::is_whitespace);
            let kw = words.next().unwrap_or("");
            let arg = words.next().unwrap_or("").trim();
            match kw {
                "ifdef" => {
                    stack.push(Frame {
                        exempt_branch: None,
                        branch: 0,
                    });
                    out.push(false);
                    continue;
                }
                "ifndef" => {
                    stack.push(Frame {
                        exempt_branch: mentions_qnx(arg).then_some(0),
                        branch: 0,
                    });
                    out.push(false);
                    continue;
                }
                "if" => {
                    stack.push(Frame {
                        exempt_branch: cond_is_non_qnx(arg).then_some(0),
                        branch: 0,
                    });
                    out.push(false);
                    continue;
                }
                "elif" => {
                    if let Some(f) = stack.last_mut() {
                        f.branch += 1;
                        if f.exempt_branch.is_none() && cond_is_non_qnx(arg) {
                            f.exempt_branch = Some(f.branch);
                        }
                    }
                    out.push(false);
                    continue;
                }
                "else" => {
                    if let Some(f) = stack.last_mut() {
                        f.branch = usize::MAX;
                    }
                    out.push(false);
                    continue;
                }
                "endif" => {
                    stack.pop();
                    out.push(false);
                    continue;
                }
                _ => {}
            }
        }
        let exempt = stack.iter().any(|f| f.exempt_branch == Some(f.branch));
        out.push(exempt);
    }
    out
}

/// Matches with an explicit cache (the pipeline reuses one cache
/// across loop iterations, §5.16.2).
pub fn match_diagnostics_cached(
    diagnostics: &[PortDiagnostic],
    repo: &Path,
    strategy: FixStrategy,
    cache: &mut MatchCache,
) -> FixPlan {
    let rules = all_rules();
    let rule23 = rules.iter().find(|r| r.id == 23).unwrap();
    let rule24 = rules.iter().find(|r| r.id == 24).unwrap();
    let mut texts: HashMap<String, String> = HashMap::new();
    let file_text = |file: &str, texts: &mut HashMap<String, String>| -> String {
        texts
            .entry(file.to_string())
            .or_insert_with(|| read_repo_file(repo, file))
            .clone()
    };

    // Guard suppression (§12.4 IT-PORT-010): diagnostics inside a
    // `__linux__`-only branch are partitioned out before matching —
    // neither fixed nor unresolved. Their ids are reported back in
    // `suppressed_by_guard` (and in `suppressed`). The same applies
    // to diagnostics inside a non-QNX branch (`#ifndef __QNX__`
    // first branch etc., spec 16.4.2): that code never compiles on
    // QNX, so no rule may fire there.
    //
    // §16.1 finding (nlohmann/json): a symbol diagnostic pointing
    // AT a conditional directive line — `#if defined(__linux__) &&
    // defined(MADV_HUGEPAGE)` — is likewise never real (compilers
    // do not diagnose `defined(X)` operands), and patching it
    // corrupted preprocessor nesting. Conditional-directive lines
    // count as guarded. `#include` lines are unaffected, so the
    // fatal-header rules still fire at their sites.
    let mut suppressed_by_guard: Vec<u64> = Vec::new();
    let effective: Vec<PortDiagnostic> = {
        let mut guard_cache: HashMap<String, Vec<bool>> = HashMap::new();
        let mut exempt_cache: HashMap<String, Vec<bool>> = HashMap::new();
        let mut text_cache: HashMap<String, String> = HashMap::new();
        let mut kept: Vec<PortDiagnostic> = Vec::new();
        for diag in diagnostics {
            let linux_guarded = diag.file != "<linker>"
                && diag.line >= 1
                && guard_cache
                    .entry(diag.file.clone())
                    .or_insert_with(|| linux_guarded_lines(&read_repo_file(repo, &diag.file)))
                    .get(diag.line as usize)
                    .copied()
                    .unwrap_or(false);
            let qnx_exempt = diag.file != "<linker>"
                && diag.line >= 1
                && exempt_cache
                    .entry(diag.file.clone())
                    .or_insert_with(|| qnx_exempt_lines(&read_repo_file(repo, &diag.file)))
                    .get(diag.line as usize)
                    .copied()
                    .unwrap_or(false);
            let guarded = linux_guarded || qnx_exempt;
            // Only when the directive mentions the diagnosed
            // symbol (the `defined(X)` artifact) — a diagnostic
            // anchored at an unrelated `#ifdef __linux__` line must
            // survive so context rules 23/24 can fire from it.
            let diag_symbol = extract_quoted_symbol(&diag.message);
            let on_conditional_directive = diag.file != "<linker>"
                && diag.line >= 1
                && text_cache
                    .entry(diag.file.clone())
                    .or_insert_with(|| read_repo_file(repo, &diag.file))
                    .lines()
                    .nth(diag.line as usize - 1)
                    .is_some_and(|l| {
                        let t = l.trim_start();
                        (t.starts_with("#if")
                            || t.starts_with("#elif")
                            || t.starts_with("#else")
                            || t.starts_with("#endif"))
                            && diag_symbol
                                .as_deref()
                                .is_some_and(|sym| t.contains(sym))
                    });
            if guarded || on_conditional_directive {
                suppressed_by_guard.push(diag.id);
            } else {
                kept.push(diag.clone());
            }
        }
        kept
    };
    let diagnostics: &[PortDiagnostic] = &effective;

    // Per-diagnostic best match: (rule, captures), memoized (§5.16.2).
    let rule_by_id: HashMap<u32, &Rule> =
        rules.iter().map(|r| (u32::from(r.id), r)).collect();
    let mut best: Vec<Option<(&Rule, HashMap<String, String>)>> = vec![None; diagnostics.len()];
    for (idx, diag) in diagnostics.iter().enumerate() {
        let hash = if diag.file == "<linker>" {
            0
        } else {
            let text = file_text(&diag.file, &mut texts);
            text_hash(&text)
        };
        let key = (diag.id, hash, strategy_key(strategy));
        if let Some(cached) = cache.map.get(&key) {
            best[idx] = cached
                .as_ref()
                .and_then(|(rule_id, captures)| rule_by_id.get(rule_id).map(|r| (*r, captures.clone())));
            continue;
        }
        let mut winner: Option<(&Rule, HashMap<String, String>)> = None;
        for rule in &rules {
            if rule.patterns.is_empty() {
                continue; // context-driven rules handled below
            }
            for pattern in &rule.patterns {
                if let Some(caps) = pattern.captures(&diag.message) {
                    let better = match &winner {
                        None => true,
                        Some((current, _)) => rule.confidence > current.confidence,
                    };
                    if better {
                        let map: HashMap<String, String> = caps
                            .iter()
                            .enumerate()
                            .filter_map(|(i, matched)| {
                                let name = pattern.capture_names().nth(i).flatten()?;
                                let value = matched?;
                                Some((name.to_string(), value.as_str().to_string()))
                            })
                            .collect();
                        winner = Some((rule, map));
                    }
                    break;
                }
            }
        }
        cache.map.insert(
            key,
            winner
                .as_ref()
                .map(|(rule, captures)| (u32::from(rule.id), captures.clone())),
        );
        best[idx] = winner;
    }

    // Context-driven rules 23/24, evaluated once per affected file.
    let mut context_items: Vec<FixPlanItem> = Vec::new();
    let mut seen_files: HashMap<String, ()> = HashMap::new();
    for diag in diagnostics {
        if diag.file == "<linker>" || seen_files.contains_key(&diag.file) {
            continue;
        }
        seen_files.insert(diag.file.clone(), ());
        let text = file_text(&diag.file, &mut texts);
        if text.contains("#define _GNU_SOURCE") && !text.contains("_QNX_SOURCE") {
            context_items.push(FixPlanItem {
                rule_id: 23,
                diagnostic_id: diag.id,
                file: diag.file.clone(),
                line: diag.line,
                action: rule23.action_for(strategy).clone(),
                captures: HashMap::new(),
            });
        }
        if has_linux_block_without_qnx(&text) {
            context_items.push(FixPlanItem {
                rule_id: 24,
                diagnostic_id: diag.id,
                file: diag.file.clone(),
                line: diag.line,
                action: rule24.action_for(strategy).clone(),
                captures: HashMap::new(),
            });
        }
    }

    // Build items, applying context filters (§5.9.3 step 2).
    let mut items: Vec<FixPlanItem> = Vec::new();
    let mut unresolved: Vec<PortDiagnostic> = Vec::new();
    for (idx, diag) in diagnostics.iter().enumerate() {
        let Some((rule, captures)) = &best[idx] else {
            unresolved.push(diag.clone());
            continue;
        };
        let mut action = rule.action_for(strategy).clone();
        // Rule 25 fills its header from the capture.
        if let FixAction::GuardInclude { header, .. } = &mut action {
            if header.is_none() {
                *header = captures.get("header").cloned();
            }
        }
        let text = if diag.file == "<linker>" {
            String::new()
        } else {
            file_text(&diag.file, &mut texts)
        };
        if fix_already_present(&action, &text, diag.line) {
            unresolved.push(diag.clone());
            continue;
        }
        items.push(FixPlanItem {
            rule_id: u32::from(rule.id),
            diagnostic_id: diag.id,
            file: diag.file.clone(),
            line: diag.line,
            action,
            captures: captures.clone(),
        });
    }
    items.extend(context_items);

    // Dedupe identical items (same rule+file+action) — a header fix
    // triggered by five diagnostics in one file applies once.
    let mut deduped: Vec<FixPlanItem> = Vec::new();
    for item in items {
        let key = (item.rule_id, item.file.clone(), item.action.clone());
        if !deduped
            .iter()
            .any(|i| (i.rule_id, i.file.clone(), i.action.clone()) == key)
        {
            deduped.push(item);
        }
    }
    let mut items = deduped;

    // Cascade suppression (§5.9.3 step 4): diagnostics mentioning a
    // cascade root's symbols are likely resolved by that fix; keep
    // them out of this iteration's plan and unresolved list.
    let all = all_rules();
    let cascade_roots: Vec<&Rule> = all.iter().filter(|r| r.cascade_root).collect();
    let root_rule_ids: std::collections::HashSet<u32> =
        cascade_roots.iter().map(|r| u32::from(r.id)).collect();
    let mut suppressed: Vec<u64> = Vec::new();
    let root_items: Vec<&FixPlanItem> = items
        .iter()
        .filter(|i| root_rule_ids.contains(&i.rule_id))
        .collect();
    if !root_items.is_empty() {
        let symbols: Vec<&&str> = cascade_roots
            .iter()
            .filter(|r| root_items.iter().any(|i| i.rule_id == u32::from(r.id)))
            .flat_map(|r| r.cascade_symbols.iter())
            .collect();
        let root_diag_ids: std::collections::HashSet<u64> =
            root_items.iter().map(|i| i.diagnostic_id).collect();
        items.retain(|item| {
            if root_diag_ids.contains(&item.diagnostic_id) {
                return true;
            }
            if symbols
                .iter()
                .any(|s| diag_message(diagnostics, item.diagnostic_id).contains(**s))
            {
                suppressed.push(item.diagnostic_id);
                return false;
            }
            true
        });
        unresolved.retain(|d| {
            if root_diag_ids.contains(&d.id) {
                return true;
            }
            if symbols.iter().any(|s| d.message.contains(**s)) {
                suppressed.push(d.id);
                return false;
            }
            true
        });
    }

    // Explicit-conflict resolution (§5.15.4) before ordering.
    let conflicts_dropped = resolve_conflicts(&mut items, &rules);

    // Plan ordering (§5.9.3 step 5): pass rank, then file, then line.
    items.sort_by(|a, b| {
        a.action
            .pass_rank()
            .cmp(&b.action.pass_rank())
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });

    suppressed.extend(suppressed_by_guard.iter().copied());

    FixPlan {
        items,
        unresolved,
        suppressed,
        suppressed_by_guard,
        conflicts_dropped,
    }
}

/// One-shot matching with a fresh cache (tests, embedders).
pub fn match_diagnostics(
    diagnostics: &[PortDiagnostic],
    repo: &Path,
    strategy: FixStrategy,
) -> FixPlan {
    match_diagnostics_cached(diagnostics, repo, strategy, &mut MatchCache::default())
}

fn diag_message(diagnostics: &[PortDiagnostic], id: u64) -> &str {
    diagnostics
        .iter()
        .find(|d| d.id == id)
        .map(|d| d.message.as_str())
        .unwrap_or("")
}

fn read_repo_file(repo: &Path, rel: &str) -> String {
    std::fs::read(repo.join(rel))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// True when the file already contains the fix's signature (§5.9.3
/// step 2 "already fixed" probe).
fn fix_already_present(action: &FixAction, text: &str, _line: u32) -> bool {
    if text.is_empty() {
        return false;
    }
    match action {
        FixAction::ReplaceInclude { to, .. } => {
            text.contains(&format!("#include <{to}>")) || text.contains(&format!("#include \"{to}\""))
        }
        FixAction::AddShimInclude { header } => text.contains(header),
        // InsertDefineGuard deliberately has no probe: if the error
        // persists after a define guard was inserted, the define did
        // not take effect (position/header interplay) and the loop
        // must be able to re-match rather than exit NoMatchingRules
        // early. The patcher makes the insert idempotent instead.
        FixAction::InsertDefineBeforeIncludes { name } => {
            text.contains(&format!("#define {name}"))
        }
        FixAction::AddElifQnxBranch => text.contains("__QNX__"),
        FixAction::GuardInclude {
            header: Some(h),
            guard,
        } => include_is_guarded(text, h, guard),
        FixAction::InsertStubs { header, guard, .. } => include_is_guarded(text, header, guard),
        _ => false,
    }
}

/// True when `#include <header>` already sits behind `guard`:
/// either inside a linux-only branch (§16.1) or directly preceded
/// (within two lines) by a directive naming the guard macro.
fn include_is_guarded(text: &str, header: &str, guard: &str) -> bool {
    // Primary (§16.1 finding): the include line sits inside a
    // linux-only branch per `linux_guarded_lines`. The previous
    // probe treated ANY preceding `#if` (e.g. `#ifdef __ANDROID__`
    // in Mosquitto) as a guard, parking diagnostics as already
    // fixed forever — a permanent false negative.
    let linux_guarded = linux_guarded_lines(text);
    let lines: Vec<&str> = text.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("#include")
            && (t.contains(&format!("<{header}>")) || t.contains(&format!("\"{header}\"")))
        {
            if guard == "__linux__" && linux_guarded.get(idx).copied().unwrap_or(false) {
                return true;
            }
            // Secondary: a directive within two lines above that
            // names the guard macro specifically.
            for back in 1..=2usize {
                if idx >= back {
                    let prev = lines[idx - back].trim_start();
                    if (prev.starts_with("#ifdef")
                        || prev.starts_with("#ifndef")
                        || prev.starts_with("#if"))
                        && prev.contains(guard)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// True when the file has an `__linux__` conditional but no `__QNX__`
/// branch anywhere (rule 24 context).
fn has_linux_block_without_qnx(text: &str) -> bool {
    let has_linux = text.contains("#ifdef __linux__")
        || text.contains("#if defined(__linux__)")
        || text.contains("#elif defined(__linux__)");
    has_linux && !text.contains("__QNX__")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::{DiagSeverity, PortDiagnostic};

    fn diag(file: &str, message: &str) -> PortDiagnostic {
        PortDiagnostic::new(
            file.into(),
            1,
            1,
            DiagSeverity::Error,
            message.into(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    fn linker(message: &str) -> PortDiagnostic {
        PortDiagnostic::new(
            "<linker>".into(),
            0,
            0,
            DiagSeverity::Error,
            message.into(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    fn write(dir: &Path, rel: &str, contents: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn catalog_has_37_rules_with_unique_ids() {
        let rules = all_rules();
        assert_eq!(rules.len(), 37);
        let mut ids: Vec<u8> = rules.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 37);
        assert_eq!(ids.first(), Some(&1));
        assert_eq!(ids.last(), Some(&37));
    }

    #[test]
    fn every_rule_fires_on_its_spec_sample() {
        // (rule id, diagnostic) — one spec-shaped sample per rule.
        // Rules 23/24 are context-driven and tested separately.
        let fatal = |header: &str| {
            diag("src/x.c", &format!("{header}: No such file or directory"))
        };
        let not_declared = |name: &str| {
            diag(
                "src/x.c",
                &format!("'{name}' was not declared in this scope"),
            )
        };
        let samples: Vec<(u8, PortDiagnostic)> = vec![
            (1, linker("ld: undefined reference to 'socket'")),
            (2, diag("src/x.c", "library 'pthread' is unnecessary")),
            (3, diag("src/x.c", "library 'rt' is unnecessary")),
            (4, diag("src/x.c", "library 'dl' is unnecessary")),
            (5, fatal("sys/epoll.h")),
            (6, fatal("sys/eventfd.h")),
            (7, fatal("sys/timerfd.h")),
            (8, fatal("sys/signalfd.h")),
            (9, not_declared("memfd_create")),
            (10, fatal("sys/prctl.h")),
            (11, fatal("sys/sendfile.h")),
            (12, fatal("linux/futex.h")),
            (13, not_declared("getrandom")),
            (14, not_declared("sched_setaffinity")),
            (15, not_declared("accept4")),
            (16, not_declared("pipe2")),
            (17, not_declared("SOCK_NONBLOCK")),
            (18, not_declared("SOCK_CLOEXEC")),
            (19, not_declared("MSG_NOSIGNAL")),
            (20, not_declared("TCP_FASTOPEN")),
            (21, not_declared("TCP_INFO")),
            (22, not_declared("SO_REUSEPORT")),
            (25, fatal("linux/loop.h")),
            (26, fatal("elf.h")),
            (27, fatal("malloc.h")),
            (28, fatal("features.h")),
            (29, fatal("execinfo.h")),
            (30, fatal("sys/inotify.h")),
            (31, not_declared("getauxval")),
            (32, not_declared("MADV_POPULATE_READ")),
            (33, not_declared("CLOCK_MONOTONIC_RAW")),
            (
                34,
                diag(
                    "src/x.c",
                    "too many arguments to function 'pthread_setname_np'",
                ),
            ),
            (35, not_declared("O_TMPFILE")),
            (
                36,
                diag("src/x.c", "unnecessary linker flags: -lpthread -lrt -ldl"),
            ),
            (37, diag("CMakeLists.txt", "Could not find compiler")),
        ];
        assert_eq!(samples.len(), 35, "23/24 are context-driven");
        let tmp = tempfile::tempdir().unwrap();
        for (rule_id, diagnostic) in &samples {
            let plan = match_diagnostics(
                std::slice::from_ref(diagnostic),
                tmp.path(),
                FixStrategy::Patch,
            );
            assert!(
                plan.items.iter().any(|i| i.rule_id == u32::from(*rule_id)),
                "rule {rule_id} did not fire on {:?} (plan: {:?})",
                diagnostic.message,
                plan.items.iter().map(|i| i.rule_id).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn memfd_header_prefers_rule9_over_generic25() {
        let tmp = tempfile::tempdir().unwrap();
        let d = diag(
            "src/x.c",
            "linux/memfd.h: No such file or directory",
        );
        let plan = match_diagnostics(&[d], tmp.path(), FixStrategy::Patch);
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].rule_id, 9);
    }

    #[test]
    fn cascade_suppression_hides_epoll_symbol_errors() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/net.c",
            "#include <sys/epoll.h>\nint main(void){return 0;}\n",
        );
        let diags = vec![
            diag("src/net.c", "sys/epoll.h: No such file or directory"),
            diag("src/net.c", "'EPOLLIN' was not declared in this scope"),
            diag("src/net.c", "'epoll_ctl' was not declared in this scope"),
            diag("src/net.c", "'something_else' was not declared in this scope"),
        ];
        let plan = match_diagnostics(&diags, tmp.path(), FixStrategy::Patch);
        assert!(plan.items.iter().any(|i| i.rule_id == 5), "{:?}", plan.items);
        assert_eq!(plan.suppressed.len(), 2, "{:?}", plan.suppressed);
        assert_eq!(plan.unresolved.len(), 1);
        assert!(plan.unresolved[0].message.contains("something_else"));
    }

    #[test]
    fn include_probe_rejects_unrelated_preceding_conditional() {
        // §16.1 Mosquitto finding: `#include <sys/epoll.h>` inside
        // `#ifdef __ANDROID__` is NOT linux-guarded; the old probe
        // accepted any preceding `#if` and parked the diagnostic.
        let android = "#ifdef __ANDROID__\n#include <sys/epoll.h>\n#endif\n";
        assert!(!include_is_guarded(android, "sys/epoll.h", "__linux__"));
        let linux = "#ifdef __linux__\n#include <sys/epoll.h>\n#endif\n";
        assert!(include_is_guarded(linux, "sys/epoll.h", "__linux__"));
        let linux_blank_between =
            "#if defined(__linux__)\n\n#include <sys/epoll.h>\n#endif\n";
        assert!(include_is_guarded(
            linux_blank_between,
            "sys/epoll.h",
            "__linux__"
        ));
    }

    #[test]
    fn rule34_fires_on_unicode_quoted_clang_diagnostic() {
        // §16.1 libuv finding: UTF-8 locales quote with ‘’/“”.
        let tmp = tempfile::tempdir().unwrap();
        let d = diag(
            "src/x.c",
            "too many arguments to function \u{2018}pthread_setname_np\u{2019}",
        );
        let plan = match_diagnostics(&[d], tmp.path(), FixStrategy::Patch);
        assert!(
            plan.items.iter().any(|i| i.rule_id == 34),
            "rule 34 did not fire: {:?}",
            plan.items.iter().map(|i| i.rule_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn symbol_diagnostic_on_conditional_directive_line_is_suppressed() {
        // §16.1 nlohmann/json finding: `defined(MADV_HUGEPAGE)` in
        // the directive itself must not produce a rule-32 patch.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/x.hpp",
            "#if defined(__linux__) && defined(MADV_HUGEPAGE)\nint huge;\n#endif\n",
        );
        let d = diag(
            "src/x.hpp",
            "'MADV_HUGEPAGE' was not declared in this scope",
        );
        // diag() helper reports line 1 by default in some fixtures;
        // the directive is line 1 here.
        let plan = match_diagnostics(std::slice::from_ref(&d), tmp.path(), FixStrategy::Patch);
        assert!(
            plan.suppressed_by_guard.contains(&d.id),
            "directive-line diagnostic not suppressed: {:?}",
            plan.items.iter().map(|i| i.rule_id).collect::<Vec<_>>()
        );
        assert!(!plan.items.iter().any(|i| i.rule_id == 32));
    }

    #[test]
    fn qnx_exempt_lines_classify_branches() {
        // Lines (1-based): 1 #ifndef __QNX__ | 2 epoll include |
        // 3 #else | 4 qnx branch | 5 #endif | 6 #if !defined(__QNX__)
        // 7 also exempt | 8 #elif defined(__linux__) | 9 NOT exempt
        // (elif of a non-QNX frame compiles on QNX) | 10 #endif |
        // 11 #ifdef __QNX__ | 12 qnx branch not exempt | 13 #endif
        let text = "\
#ifndef __QNX__
#include <sys/epoll.h>
#else
int qnx_branch;
#endif
#if !defined(__QNX__)
int also_exempt;
#elif defined(__linux__)
int elif_not_exempt;
#endif
#ifdef __QNX__
int qnx_only;
#endif
";
        let e = qnx_exempt_lines(text);
        assert!(e[2], "first branch of #ifndef __QNX__ is exempt");
        assert!(!e[4], "#else of #ifndef __QNX__ is QNX code");
        assert!(e[7], "#if !defined(__QNX__) first branch is exempt");
        assert!(!e[9], "#elif branch compiles on QNX: not exempt");
        assert!(!e[12], "#ifdef __QNX__ branch is never exempt");
    }

    #[test]
    fn ifndef_qnx_block_is_exempt_from_all_rules() {
        // Spec 16.4.2 exact example: zero rule matches inside
        // #ifndef __QNX__, while the same include outside it fires.
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/guarded.c",
            "#ifndef __QNX__\n#include <sys/epoll.h>\n#endif\nint guarded_ok(void){return 0;}\n",
        );
        write(
            tmp.path(),
            "src/plain.c",
            "#include <sys/epoll.h>\nint plain(void){return 0;}\n",
        );
        let mk = |file: &str, line: u32| {
            PortDiagnostic::new(
                file.into(),
                line,
                1,
                DiagSeverity::Error,
                "sys/epoll.h: No such file or directory".into(),
                None,
                Vec::new(),
                Vec::new(),
                None,
            )
        };
        let guarded = mk("src/guarded.c", 2);
        let plain = mk("src/plain.c", 1);
        let guarded_id = guarded.id;
        let plan = match_diagnostics(&[guarded, plain], tmp.path(), FixStrategy::Patch);
        assert!(
            plan.suppressed_by_guard.contains(&guarded_id),
            "exempt diagnostic partitioned as suppressed_by_guard"
        );
        assert!(
            !plan.items.iter().any(|i| i.file == "src/guarded.c"),
            "no rule fires inside #ifndef __QNX__: {:?}",
            plan.items
        );
        assert!(
            plan.items
                .iter()
                .any(|i| i.file == "src/plain.c" && i.rule_id == 5),
            "unguarded include still fixed: {:?}",
            plan.items
        );
    }

    #[test]
    fn linux_guarded_lines_classify_branches() {
        // Lines (1-based): 1 #ifdef __linux__ | 2 epoll | 3 #else |
        // 4 socket | 5 #endif | 6 #ifndef __linux__ | 7 netinet |
        // 8 #else | 9 epoll | 10 #endif | 11 #if HAVE_EPOLL |
        // 12 epoll | 13 #endif | 14 int x;
        let text = "\
#ifdef __linux__
#include <sys/epoll.h>
#else
#include <sys/socket.h>
#endif
#ifndef __linux__
#include <netinet/in.h>
#else
#include <sys/epoll.h>
#endif
#if defined(HAVE_EPOLL)
#include <sys/epoll.h>
#endif
int x;
";
        let g = linux_guarded_lines(text);
        assert!(g[2], "ifdef __linux__ branch is linux-only");
        assert!(!g[4], "#else of ifdef __linux__ is the non-Linux path");
        assert!(!g[7], "#ifndef __linux__ first branch is non-Linux");
        assert!(g[9], "#else of ifndef __linux__ is Linux-only");
        assert!(!g[12], "feature guard is not linux-only");
        assert!(!g[14], "after #endif nothing is guarded");
    }

    #[test]
    fn guarded_diagnostic_suppressed_not_fixed() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/platform.c",
            "#ifdef __linux__\n#include <sys/epoll.h>\n#endif\nint p;\n",
        );
        write(tmp.path(), "src/main.c", "#include <sys/epoll.h>\nint m;\n");
        let guarded = PortDiagnostic::new(
            "src/platform.c".into(),
            2,
            1,
            DiagSeverity::Error,
            "sys/epoll.h: No such file or directory".into(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        );
        let plain = PortDiagnostic::new(
            "src/main.c".into(),
            1,
            1,
            DiagSeverity::Error,
            "sys/epoll.h: No such file or directory".into(),
            None,
            Vec::new(),
            Vec::new(),
            None,
        );
        let g_id = guarded.id;
        let plan = match_diagnostics(&[guarded, plain], tmp.path(), FixStrategy::Patch);
        assert_eq!(plan.suppressed_by_guard, vec![g_id]);
        assert!(plan.suppressed.contains(&g_id));
        assert!(
            !plan.unresolved.iter().any(|d| d.id == g_id),
            "guarded diagnostic is not unresolved"
        );
        assert!(
            plan.items
                .iter()
                .any(|i| i.file == "src/main.c" && i.rule_id == 5),
            "unguarded fix still planned: {:?}",
            plan.items
        );
        assert!(
            !plan.items.iter().any(|i| i.file == "src/platform.c"),
            "no fix planned inside the guard: {:?}",
            plan.items
        );
    }

    #[test]
    fn already_fixed_probe_skips_applied_include_swap() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/net.c",
            "#include <qnxcompat/epoll.h>\nint main(void){return 0;}\n",
        );
        let d = diag("src/net.c", "sys/epoll.h: No such file or directory");
        let plan = match_diagnostics(&[d], tmp.path(), FixStrategy::Patch);
        assert!(plan.items.is_empty(), "{:?}", plan.items);
        assert_eq!(plan.unresolved.len(), 1);
    }

    #[test]
    fn context_rules_23_and_24_fire_from_file_shape() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "src/a.c",
            "#define _GNU_SOURCE\n#include <stdio.h>\nint main(void){return 0;}\n",
        );
        write(
            tmp.path(),
            "src/b.c",
            "#ifdef __linux__\nint linux_only(void){return 1;}\n#endif\n",
        );
        let diags = vec![
            diag("src/a.c", "'whatever' was not declared in this scope"),
            diag("src/b.c", "'other' was not declared in this scope"),
        ];
        let plan = match_diagnostics(&diags, tmp.path(), FixStrategy::Patch);
        let ids: Vec<u32> = plan.items.iter().map(|i| i.rule_id).collect();
        assert!(ids.contains(&23), "{ids:?}");
        assert!(ids.contains(&24), "{ids:?}");
    }

    #[test]
    fn shim_strategy_swaps_api_actions_only() {
        let tmp = tempfile::tempdir().unwrap();
        let d = diag("src/x.c", "'accept4' was not declared in this scope");
        let patch = match_diagnostics(std::slice::from_ref(&d), tmp.path(), FixStrategy::Patch);
        assert!(matches!(
            patch.items[0].action,
            FixAction::ReplaceCall { .. }
        ));
        let shim = match_diagnostics(&[d], tmp.path(), FixStrategy::Shim);
        assert!(matches!(
            shim.items[0].action,
            FixAction::AddShimInclude { .. }
        ));
        // Linker rules keep their patch action in shim mode (§5.10.7).
        let d = linker("ld: undefined reference to 'socket'");
        let shim = match_diagnostics(&[d], tmp.path(), FixStrategy::Shim);
        assert!(matches!(
            shim.items[0].action,
            FixAction::AddLinkFlag(ref f) if f == "-lsocket"
        ));
    }

    #[test]
    fn plan_ordering_file_level_first() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "src/x.c", "int f(void){return accept4(1,0,0,0);}\n");
        let diags = vec![
            diag("src/x.c", "'accept4' was not declared in this scope"),
            diag("src/x.c", "sys/epoll.h: No such file or directory"),
        ];
        let plan = match_diagnostics(&diags, tmp.path(), FixStrategy::Patch);
        let ranks: Vec<u8> = plan.items.iter().map(|i| i.action.pass_rank()).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
    }

    #[test]
    fn explicit_conflicts_keep_higher_confidence() {
        fn fake_rule(id: u8, confidence: Confidence, conflicts: &'static [u8]) -> Rule {
            Rule {
                id,
                name: "fake",
                description: "fake rule",
                conflicts_with: conflicts,
                category: RuleCategory::Api,
                confidence,
                cascade_root: false,
                cascade_symbols: &[],
                upstream_friendly: true,
                patterns: Vec::new(),
                patch: FixAction::Manual { guidance: String::new() },
                shim: None,
            }
        }
        fn item(rule_id: u32) -> FixPlanItem {
            FixPlanItem {
                rule_id,
                diagnostic_id: rule_id as u64,
                file: "src/x.c".into(),
                line: 1,
                action: FixAction::Manual { guidance: String::new() },
                captures: HashMap::new(),
            }
        }
        let rules = vec![
            fake_rule(90, Confidence::Low, &[91]),
            fake_rule(91, Confidence::High, &[]),
            fake_rule(92, Confidence::Medium, &[93]),
            fake_rule(93, Confidence::Medium, &[]),
        ];
        // Low (90) vs High (91): High wins regardless of order.
        let mut items = vec![item(90), item(91)];
        let dropped = resolve_conflicts(&mut items, &rules);
        assert_eq!(items.iter().map(|i| i.rule_id).collect::<Vec<_>>(), vec![91]);
        assert_eq!(dropped, vec![90]);
        // Equal confidence: lower id wins.
        let mut items = vec![item(93), item(92)];
        let dropped = resolve_conflicts(&mut items, &rules);
        assert_eq!(items.iter().map(|i| i.rule_id).collect::<Vec<_>>(), vec![92]);
        assert_eq!(dropped, vec![93]);
        // No real catalog rule declares conflicts today (§5.9.2 audit).
        assert!(all_rules().iter().all(|r| r.conflicts_with.is_empty()));
    }

    #[test]
    fn perf_match_1000_diagnostics_cached_second_pass() {
        // §5.16.3 target: <2s for 1000 diagnostics × 37 rules on an
        // SDP host; debug-build bound here is 10× looser.
        let tmp = tempfile::tempdir().unwrap();
        let messages = [
            "'accept4' was not declared in this scope",
            "sys/epoll.h: No such file or directory",
            "'SOCK_NONBLOCK' was not declared in this scope",
            "'getrandom' was not declared in this scope",
        ];
        let diags: Vec<PortDiagnostic> = (0..1000)
            .map(|i| {
                let mut d = diag("src/x.c", messages[i % messages.len()]);
                d.line = (i % 500) as u32 + 1;
                d
            })
            .collect();
        let mut cache = MatchCache::default();
        let start = std::time::Instant::now();
        let first = match_diagnostics_cached(&diags, tmp.path(), FixStrategy::Patch, &mut cache);
        let first_elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let second = match_diagnostics_cached(&diags, tmp.path(), FixStrategy::Patch, &mut cache);
        let second_elapsed = start.elapsed();
        assert_eq!(first.items.len(), second.items.len());
        assert!(
            first_elapsed.as_secs() < 15,
            "first match pass took {first_elapsed:?}"
        );
        assert!(
            second_elapsed.as_secs() < 15,
            "cached match pass took {second_elapsed:?}"
        );
    }
}
