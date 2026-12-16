//! §5.15.2 — cross-run rule effectiveness tracking.
//!
//! Each porting run records one [`RuleOutcome`] per rule per
//! iteration (its diagnostics gone / persisted / reverted after
//! the rebuild). At Stage 12 those observations merge into a
//! persistent JSON store (`Paths::rule_stats_path()`) so rule
//! quality accumulates across runs: low fixed-rates flag rules
//! for improvement, high regressed-rates flag rules for scrutiny.

use std::collections::BTreeMap;
use std::path::PathBuf;

use foundry_core::paths::Paths;
use serde::{Deserialize, Serialize};

use crate::state::{RuleEffect, RuleOutcome};

/// Accumulated outcomes for one rule across all runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleStatsEntry {
    /// Total observations (rule-iterations).
    pub fires: u64,
    /// Observations where the addressed errors disappeared.
    pub fixed: u64,
    /// Observations where the addressed errors persisted.
    pub persisted: u64,
    /// Observations reverted by the regression handler.
    pub regressed: u64,
    /// Projects (repo names) this rule fired on.
    pub projects: Vec<String>,
}

/// The persisted effectiveness store.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleStatsStore {
    /// Per-rule accumulations, keyed by rule id.
    pub entries: BTreeMap<u32, RuleStatsEntry>,
    /// Set when an unreadable store file was moved aside at load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrupt_backup: Option<PathBuf>,
}

impl RuleStatsStore {
    /// Loads the store, starting fresh when missing. A corrupt
    /// file is moved to `<path>.corrupt` and reported via
    /// `corrupt_backup` rather than failing the port.
    pub fn load(paths: &Paths) -> Self {
        let path = paths.rule_stats_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str::<RuleStatsStore>(&text) {
            Ok(store) => store,
            Err(_) => {
                let backup = path.with_extension("json.corrupt");
                let _ = std::fs::rename(&path, &backup);
                Self {
                    entries: BTreeMap::new(),
                    corrupt_backup: Some(backup),
                }
            }
        }
    }

    /// Merges one run's observations for `project`.
    pub fn record(&mut self, outcomes: &[RuleOutcome], project: &str) {
        for outcome in outcomes {
            let entry = self.entries.entry(outcome.rule_id).or_default();
            entry.fires += 1;
            match outcome.effect {
                RuleEffect::Fixed => entry.fixed += 1,
                RuleEffect::Persisted => entry.persisted += 1,
                RuleEffect::Regressed => entry.regressed += 1,
            }
            if !entry.projects.iter().any(|p| p == project) {
                entry.projects.push(project.to_string());
            }
        }
        for entry in self.entries.values_mut() {
            entry.projects.sort();
        }
    }

    /// Writes the store (temp file + rename, parent created).
    pub fn save(&self, paths: &Paths) -> Result<(), String> {
        let path = paths.rule_stats_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| format!("could not serialize rule stats: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .map_err(|e| format!("could not store {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(rule_id: u32, iteration: u32, effect: RuleEffect) -> RuleOutcome {
        RuleOutcome {
            rule_id,
            iteration,
            effect,
        }
    }

    #[test]
    fn record_and_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let mut store = RuleStatsStore::load(&paths);
        assert!(store.entries.is_empty());
        store.record(
            &[
                outcome(5, 1, RuleEffect::Fixed),
                outcome(5, 2, RuleEffect::Persisted),
                outcome(17, 1, RuleEffect::Regressed),
            ],
            "spdlog",
        );
        store.record(&[outcome(5, 1, RuleEffect::Fixed)], "spdlog");
        store.record(&[outcome(5, 1, RuleEffect::Fixed)], "zlib");
        store.save(&paths).unwrap();

        let loaded = RuleStatsStore::load(&paths);
        let e5 = &loaded.entries[&5];
        assert_eq!(e5.fires, 4);
        assert_eq!(e5.fixed, 3);
        assert_eq!(e5.persisted, 1);
        assert_eq!(e5.projects, vec!["spdlog".to_string(), "zlib".to_string()]);
        assert_eq!(loaded.entries[&17].regressed, 1);
    }

    #[test]
    fn corrupt_store_is_backed_up_not_fatal() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let path = paths.rule_stats_path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{not json").unwrap();
        let store = RuleStatsStore::load(&paths);
        assert!(store.entries.is_empty());
        assert!(store.corrupt_backup.is_some());
        assert!(!path.exists());
    }
}
