//! §7.1.2 capabilities database: maps executable basenames (or
//! patterns) to required/recommended abilities, plus the known-
//! ability vocabulary used by BF-SEC-005's did-you-mean.
//!
//! The built-in contents are transcribed from the spec examples
//! (io-sock, slogger2, io-blk, devn-*/devnp-* patterns) and are
//! **NOT VERIFIED** against a real SDP 8.0 install — this host has
//! none. Teams can override/extend via `--capabilities-db` TOML:
//!
//! ```toml
//! [[services]]
//! name = "my-driver"            # exact basename; trailing '*' = prefix
//! required = ["net_config"]
//! recommended = ["io_net"]
//! logs_at_startup = false
//!
//! [known_abilities]
//! extra = ["my_ability"]
//! ```

use std::path::Path;

use serde::Deserialize;

/// How an entry matches an executable basename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryPattern {
    Exact(String),
    Prefix(String),
    Substring(String),
}

impl EntryPattern {
    /// Pattern identity for TOML-override replacement.
    fn same_as(&self, other: &EntryPattern) -> bool {
        match (self, other) {
            (EntryPattern::Exact(a), EntryPattern::Exact(b)) => a.eq_ignore_ascii_case(b),
            (EntryPattern::Prefix(a), EntryPattern::Prefix(b)) => a.eq_ignore_ascii_case(b),
            (EntryPattern::Substring(a), EntryPattern::Substring(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}

/// One capabilities-DB entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityEntry {
    pub pattern: EntryPattern,
    pub required: Vec<String>,
    pub recommended: Vec<String>,
    /// Service emits log messages during startup (BF-SVC-002).
    pub logs_at_startup: bool,
}

impl CapabilityEntry {
    fn exact(name: &str, required: &[&str], logs_at_startup: bool) -> Self {
        CapabilityEntry {
            pattern: EntryPattern::Exact(name.to_string()),
            required: required.iter().map(|s| s.to_string()).collect(),
            recommended: Vec::new(),
            logs_at_startup,
        }
    }
    fn prefix(name: &str, required: &[&str], recommended: &[&str], logs_at_startup: bool) -> Self {
        CapabilityEntry {
            pattern: EntryPattern::Prefix(name.to_string()),
            required: required.iter().map(|s| s.to_string()).collect(),
            recommended: recommended.iter().map(|s| s.to_string()).collect(),
            logs_at_startup,
        }
    }
    /// Case-insensitive basename match.
    pub fn matches(&self, basename: &str) -> bool {
        let b = basename.to_ascii_lowercase();
        match &self.pattern {
            EntryPattern::Exact(name) => b == name.to_ascii_lowercase(),
            EntryPattern::Prefix(p) => b.starts_with(&p.to_ascii_lowercase()),
            EntryPattern::Substring(s) => b.contains(&s.to_ascii_lowercase()),
        }
    }
}

/// The capabilities database (built-in + optional TOML overlay).
#[derive(Debug, Clone, Default)]
pub struct CapabilitiesDb {
    entries: Vec<CapabilityEntry>,
    known_abilities: Vec<String>,
}

const KNOWN_ABILITIES: &[&str] = &[
    "net_config",
    "net_control",
    "io_net",
    "io_priv",
    "io_port",
    "slog2_write",
    "diskaccess",
    "setuid",
    "setgid",
    "realtime",
    "clock_gettime",
    "clock_settime",
    "mlock",
    "munlock",
    "shmem_create",
    "msg_create",
    "sem_create",
    "signal",
    "sigaction",
    "socket",
    "tty",
    "pty",
    "random",
    "entropy",
    "spawn",
    "sched_policy",
    "priority",
    "timer_create",
    "aio",
    "mq_open",
    "shm_open",
    "devctl",
    "resource",
    "memory",
    "interrupt_attach",
    "thread_create",
    "process_create",
    "filesystem",
    "mount",
    "raw_disk",
    "usb",
    "audio",
    "graphics",
    "input",
    "power",
    "thermal",
    "wallclock",
];

impl CapabilitiesDb {
    /// The built-in database (§7.1.2 examples + minimal service
    /// entries). Contents are NOT VERIFIED against real SDP.
    pub fn builtin() -> CapabilitiesDb {
        CapabilitiesDb {
            entries: vec![
                CapabilityEntry::exact("io-sock", &["net_config", "net_control", "io_net"], true),
                CapabilityEntry::exact("io-pkt", &["net_config", "io_net"], true),
                CapabilityEntry::exact("slogger2", &["slog2_write"], false),
                CapabilityEntry::exact("slogger", &[], false),
                CapabilityEntry::exact("io-blk", &["diskaccess"], true),
                CapabilityEntry::exact("pipe", &[], false),
                CapabilityEntry::exact("random", &[], false),
                CapabilityEntry::exact("mqueue", &[], false),
                CapabilityEntry::exact("devc-pty", &[], false),
                // DoD-required entries (contents NOT VERIFIED
                // against a real SDP 8.0 install — see audit §4):
                CapabilityEntry::exact("sshd", &["io_net"], false),
                CapabilityEntry::exact("pci-server", &["io_priv"], false),
                CapabilityEntry::prefix("devn-", &["net_config"], &["io_net"], true),
                CapabilityEntry::prefix("devnp-", &["net_config"], &["io_net"], true),
                CapabilityEntry::prefix("deva-", &[], &[], false),
                CapabilityEntry::prefix("devc-", &[], &[], false),
            ],
            known_abilities: KNOWN_ABILITIES.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// All entries (for tests/reporting).
    pub fn entries(&self) -> &[CapabilityEntry] {
        &self.entries
    }

    /// Best entry for a basename: exact beats prefix beats
    /// substring; first match wins within a class.
    pub fn entry_for(&self, basename: &str) -> Option<&CapabilityEntry> {
        for kind in 0..3 {
            for e in &self.entries {
                let class = match &e.pattern {
                    EntryPattern::Exact(_) => 0,
                    EntryPattern::Prefix(_) => 1,
                    EntryPattern::Substring(_) => 2,
                };
                if class == kind && e.matches(basename) {
                    return Some(e);
                }
            }
        }
        None
    }

    /// Is this ability name in the known vocabulary?
    /// (Case-insensitive, per §7.1.4 usage in BF-SEC-005.)
    pub fn is_known_ability(&self, name: &str) -> bool {
        self.known_abilities
            .iter()
            .any(|a| a.eq_ignore_ascii_case(name))
    }

    /// Closest known ability within edit distance 2 (§7.1.4).
    pub fn did_you_mean(&self, name: &str) -> Option<String> {
        let mut best: Option<(usize, &String)> = None;
        for cand in &self.known_abilities {
            let d = levenshtein(name, cand);
            if d <= 2 && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                best = Some((d, cand));
            }
        }
        best.map(|(_, c)| c.clone())
    }

    /// Load a TOML overlay file and merge it over this database:
    /// same-pattern service entries replace built-ins, new
    /// entries append, extra abilities union in. `Err` on IO or
    /// TOML syntax failure (CLI maps it to exit 2).
    pub fn with_toml_file(&self, path: &Path) -> Result<CapabilitiesDb, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read capabilities DB '{}': {e}", path.display()))?;
        let parsed: CapabilitiesFile = toml::from_str(&text)
            .map_err(|e| format!("invalid capabilities DB '{}': {e}", path.display()))?;
        let mut merged = self.clone();
        for svc in parsed.services {
            let pattern = match svc.name.strip_suffix('*') {
                Some(prefix) => EntryPattern::Prefix(prefix.to_string()),
                None => EntryPattern::Exact(svc.name.clone()),
            };
            let entry = CapabilityEntry {
                pattern,
                required: svc.required,
                recommended: svc.recommended,
                logs_at_startup: svc.logs_at_startup,
            };
            if let Some(slot) = merged
                .entries
                .iter_mut()
                .find(|e| e.pattern.same_as(&entry.pattern))
            {
                *slot = entry;
            } else {
                merged.entries.push(entry);
            }
        }
        for ability in parsed.known_abilities.extra {
            if !merged.is_known_ability(&ability) {
                merged.known_abilities.push(ability);
            }
        }
        Ok(merged)
    }
}

#[derive(Debug, Deserialize, Default)]
struct CapabilitiesFile {
    #[serde(default)]
    services: Vec<ServiceToml>,
    #[serde(default)]
    known_abilities: KnownAbilitiesToml,
}

#[derive(Debug, Deserialize)]
struct ServiceToml {
    name: String,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    recommended: Vec<String>,
    #[serde(default)]
    logs_at_startup: bool,
}

#[derive(Debug, Deserialize, Default)]
struct KnownAbilitiesToml {
    #[serde(default)]
    extra: Vec<String>,
}

/// Levenshtein edit distance over chars, two-row DP (§7.1.4),
/// case-insensitive.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().map(|c| c.to_ascii_lowercase()).collect();
    let b: Vec<char> = b.chars().map(|c| c.to_ascii_lowercase()).collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur: Vec<usize> = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn builtin_lookup_exact_prefix_substring() {
        let db = CapabilitiesDb::builtin();
        let io_sock = db.entry_for("io-sock").expect("io-sock entry");
        assert!(io_sock.required.iter().any(|r| r == "net_config"));
        assert!(io_sock.logs_at_startup);
        let devnp = db.entry_for("devnp-e1000.so").expect("prefix entry");
        assert_eq!(devnp.required, vec!["net_config"]);
        assert!(
            db.entry_for("/usr/bin/io-sock").is_none(),
            "basename expected"
        );
        assert!(db.entry_for("something-else").is_none());
        // Case-insensitive exact.
        assert!(db.entry_for("IO-SOCK").is_some());
    }

    #[test]
    fn did_you_mean_within_two_edits() {
        let db = CapabilitiesDb::builtin();
        assert_eq!(db.did_you_mean("net_confg").as_deref(), Some("net_config"));
        assert_eq!(
            db.did_you_mean("slog2_writ").as_deref(),
            Some("slog2_write")
        );
        assert_eq!(db.did_you_mean("zzzzqqqq"), None);
        assert!(db.is_known_ability("NET_CONFIG"));
        assert!(!db.is_known_ability("net_confg"));
    }

    #[test]
    fn levenshtein_basics() {
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("abc", ""), 3);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("NET_CONFIG", "net_config"), 0);
    }

    #[test]
    fn toml_overlay_replaces_and_extends() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("caps.toml");
        fs::write(
            &p,
            "[[services]]\nname = \"io-sock\"\nrequired = [\"net_config\"]\nlogs_at_startup = true\n\n\
             [[services]]\nname = \"my-driver*\"\nrequired = [\"io_priv\"]\n\n\
             [known_abilities]\nextra = [\"my_ability\"]\n",
        )
        .unwrap();
        let db = CapabilitiesDb::builtin().with_toml_file(&p).unwrap();
        let io_sock = db.entry_for("io-sock").unwrap();
        assert_eq!(io_sock.required, vec!["net_config"], "replaced entry");
        let mine = db.entry_for("my-driver-7").expect("prefix overlay");
        assert_eq!(mine.required, vec!["io_priv"]);
        assert!(db.is_known_ability("my_ability"));
        // Built-ins not mentioned survive.
        assert!(db.entry_for("slogger2").is_some());
    }

    #[test]
    fn dod_nine_service_entries_present() {
        // Phase 7 DoD: built-in DB contains at least these nine.
        let db = CapabilitiesDb::builtin();
        for name in [
            "slogger2",
            "io-sock",
            "io-blk",
            "pipe",
            "random",
            "mqueue",
            "devc-pty",
            "sshd",
            "pci-server",
        ] {
            assert!(db.entry_for(name).is_some(), "missing DB entry for {name}");
        }
        // DoD did-you-mean case: transposed letters are distance 2.
        assert_eq!(db.did_you_mean("net_cofig").as_deref(), Some("net_config"));
        assert_eq!(db.did_you_mean("completely_different"), None);
    }

    #[test]
    fn toml_invalid_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("bad.toml");
        fs::write(&p, "this is = not [valid").unwrap();
        assert!(CapabilitiesDb::builtin().with_toml_file(&p).is_err());
        assert!(CapabilitiesDb::builtin()
            .with_toml_file(&tmp.path().join("missing.toml"))
            .is_err());
    }
}
