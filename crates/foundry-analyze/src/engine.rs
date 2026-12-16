//! §7.1.3 rule execution engine: category order
//! DEP → SEC → SVC → STR → BP, then dedup by
//! (rule, file, physical line, node kind, matched text) —
//! include grafting can otherwise double-report one logical
//! line analyzed twice.

use std::collections::HashSet;

use crate::abt::BuildfileRoot;
use crate::capabilities::CapabilitiesDb;
use crate::rules::{
    check_best_practices, check_deprecated, check_security, check_services, check_structure,
    Finding, RuleContext,
};

/// Run all rule categories over the ABT and return the
/// deduplicated finding set (category order preserved).
pub fn run_rules(root: &BuildfileRoot, db: &CapabilitiesDb, ctx: &RuleContext) -> Vec<Finding> {
    let mut out = Vec::new();
    out.extend(check_deprecated(root));
    out.extend(check_security(root, db));
    out.extend(check_services(root, db, ctx));
    out.extend(check_structure(root, ctx));
    out.extend(check_best_practices(root, ctx));

    let mut seen: HashSet<(&str, String, u32, &str, String)> = HashSet::new();
    out.retain(|f| {
        seen.insert((
            f.rule_id,
            f.file.clone(),
            f.physical_line,
            f.node_kind,
            f.matched_text.clone(),
        ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_buildfile;
    use crate::rules::ServicesProfile;
    use std::fs;

    /// Lint an in-memory buildfile snippet (hermetic ctx:
    /// no QNX_TARGET, no arch).
    pub(crate) fn lint(src: &str) -> Vec<Finding> {
        lint_with(src, ServicesProfile::Standard)
    }

    pub(crate) fn lint_with(src: &str, profile: ServicesProfile) -> Vec<Finding> {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("sample.buildfile");
        fs::write(&p, src).unwrap();
        let outcome = parse_buildfile(&p).unwrap();
        let db = CapabilitiesDb::builtin();
        let mut ctx = RuleContext::new(profile, p.display().to_string());
        ctx.qnx_target = None;
        ctx.arch = None;
        run_rules(&outcome.root, &db, &ctx)
    }

    pub(crate) fn fires(findings: &[Finding], rule: &str) -> bool {
        findings.iter().any(|f| f.rule_id == rule)
    }

    #[test]
    fn every_rule_fires_on_its_spec_sample() {
        let samples: &[(&str, &str)] = &[
            ("BF-DEP-001", "[+script]\nslogger &\n"),
            ("BF-DEP-002", "[+script]\nio-pkt -ptcpip &\n"),
            ("BF-DEP-003", "[image]\n${QNX_TARGET}/devnp-e1000.so\n"),
            ("BF-DEP-004", "[virtual]\n${QNX_TARGET}/procnto-smp\n"),
            ("BF-DEP-005", "[image]\n${QNX_TARGET}/devi-hid.so\n"),
            ("BF-DEP-006", "[image]\n${QNX_TARGET}/npm-qnet\n"),
            ("BF-DEP-007", "[+script]\nqtalk\n"),
            ("BF-DEP-008", "[+script]\nio-net -ptcpip\n"),
            ("BF-DEP-009", "[image]\n${QNX_TARGET}/deva-ctrl-ac97.so\n"),
            ("BF-DEP-010", "[+script]\npci-bkwd-compat\n"),
            (
                "BF-SEC-001",
                "[image]\n${QNX_TARGET}/io-sock [abilities=io_net]\n",
            ),
            ("BF-SEC-002", "[image]\n${QNX_TARGET}/io-sock\n"),
            (
                "BF-SEC-003",
                "[image]\n${QNX_TARGET}/custom-tool [uid=0 perms=0755]\n",
            ),
            (
                "BF-SEC-004",
                "[image]\n${QNX_TARGET}/custom-tool [uid=0 perms=0777]\n",
            ),
            (
                "BF-SEC-005",
                "[image]\n${QNX_TARGET}/io-sock [abilities=net_confg]\n",
            ),
            (
                "BF-SEC-006",
                "[image]\n${QNX_TARGET}/myapp [abilities=io_priv]\n",
            ),
            ("BF-SVC-001", "[+script]\nrandom\n"),
            ("BF-SVC-002", "[+script]\nio-sock\nslogger2 -b 1k\n"),
            (
                "BF-SVC-003",
                "[+script]\nslogger2 -b 1k\nrandom\nksh\n",
            ),
            (
                "BF-SVC-004",
                "[+script]\nslogger2 -b 1k\npipe\nksh\n",
            ),
            (
                "BF-SVC-005",
                "[+script]\nslogger2 -b 1k\nio-sock\nrandom\npipe\nksh\n",
            ),
            (
                "BF-SVC-006",
                "[image]\n${QNX_TARGET}/mq_worker\n[+script]\nslogger2 -b 1k\npipe\nrandom\nksh\n",
            ),
            (
                "BF-SVC-007",
                "[+script]\nslogger2 -b 1k\npipe\nrandom\nsshd\nksh\n",
            ),
            (
                "BF-SVC-008",
                "[+script]\nslogger2 -b 1k\npipe\npipe\nrandom\nksh\n",
            ),
            ("BF-STR-001", "[+script_postload]\nmyapp\n"),
            ("BF-STR-002", "[image]\nrelative/missing.so\n"),
            ("BF-STR-006", "[+script]\nslogger2 -b 1k &\nio-sock\n"),
            ("BF-BP-001", "[+script]\nsomeapp\n"),
            ("BF-BP-002", "[+script]\nslogger2\n"),
            ("BF-BP-003", "[+script]\nnice -n -20 slogger2\n"),
            (
                "BF-BP-004",
                "[+script]\nslogger2 -b 1k\npipe\nrandom\n",
            ),
            (
                "BF-BP-005",
                "[image]\n${QNX_TARGET}/libunused.so\n[+script]\nslogger2 -b 1k\npipe\nrandom\nksh\n",
            ),
        ];
        assert_eq!(samples.len(), 32, "32 samples here; STR-003/004/005 below");
        for (rule, src) in samples {
            let findings = lint(src);
            assert!(
                fires(&findings, rule),
                "{rule} must fire on its sample; got {:?}",
                findings.iter().map(|f| f.rule_id).collect::<Vec<_>>()
            );
        }
        // DEP-003 also fires via -d argument.
        let findings = lint("[+script]\nio-sock -d devnp-e1000\n");
        assert!(fires(&findings, "BF-DEP-003"), "DEP-003 -d form");
    }

    #[test]
    fn str003_str004_str005_samples() {
        // STR-003: QNX_TARGET set, path missing underneath it.
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("s.buildfile");
        fs::write(&p, "[image]\n${QNX_TARGET}/usr/bin/gone\n").unwrap();
        let outcome = parse_buildfile(&p).unwrap();
        let db = CapabilitiesDb::builtin();
        let mut ctx = RuleContext::new(ServicesProfile::Standard, p.display().to_string());
        ctx.qnx_target = Some(tmp.path().to_path_buf());
        ctx.arch = None;
        let findings = run_rules(&outcome.root, &db, &ctx);
        assert!(fires(&findings, "BF-STR-003"), "{findings:?}");

        // STR-004: virtual cpu vs --arch.
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("s.buildfile");
        fs::write(
            &p,
            "[virtual cpu=x86_64]\n${QNX_TARGET}/procnto-smp-instr\n",
        )
        .unwrap();
        let outcome = parse_buildfile(&p).unwrap();
        let mut ctx = RuleContext::new(ServicesProfile::Standard, p.display().to_string());
        ctx.qnx_target = None;
        ctx.arch = Some("aarch64".to_string());
        let findings = run_rules(&outcome.root, &db, &ctx);
        assert!(fires(&findings, "BF-STR-004"), "{findings:?}");

        // STR-005: include chain deeper than 5.
        let tmp = tempfile::tempdir().unwrap();
        for i in (0..=6).rev() {
            let body = if i == 6 {
                "[image]\n${QNX_TARGET}/deep.so\n".to_string()
            } else {
                format!("%include \"c{}.buildfile\"\n", i + 1)
            };
            fs::write(tmp.path().join(format!("c{i}.buildfile")), body).unwrap();
        }
        let outcome = parse_buildfile(&tmp.path().join("c0.buildfile")).unwrap();
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        let mut ctx = RuleContext::new(ServicesProfile::Standard, "c0".to_string());
        ctx.qnx_target = None;
        let findings = run_rules(&outcome.root, &db, &ctx);
        assert!(fires(&findings, "BF-STR-005"), "{findings:?}");
    }

    #[test]
    fn benign_modern_buildfile_produces_no_findings() {
        let good = "\
[image]\n\
${QNX_TARGET}/usr/bin/io-sock [uid=0 perms=0755 abilities=io_net,net_config,net_control]\n\
${QNX_TARGET}/usr/bin/slogger2 [uid=0 perms=0755 abilities=slog2_write]\n\
${QNX_TARGET}/usr/bin/random [perms=0755]\n\
${QNX_TARGET}/usr/bin/pipe [perms=0755]\n\
${QNX_TARGET}/bin/ksh [perms=0750]\n\
[+script]\n\
slogger2 -b 64k &\n\
waitfor /dev/slog2\n\
random\n\
pipe\n\
io-sock\n\
ksh\n";
        let findings = lint(good);
        assert!(
            findings.is_empty(),
            "benign corpus must be clean; got {:?}",
            findings
                .iter()
                .map(|f| (f.rule_id, &f.matched_text))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn services_profile_gates_svc_rules() {
        let src = "[+script]\npipe\nksh\n";
        // Minimal: SVC-001 downgraded to WARNING, SVC-004 inactive.
        let findings = lint_with(src, ServicesProfile::Minimal);
        let svc1 = findings.iter().find(|f| f.rule_id == "BF-SVC-001").unwrap();
        assert_eq!(svc1.severity, crate::abt::LintSeverity::Warning);
        assert!(
            !fires(&findings, "BF-SVC-004"),
            "random check off at minimal"
        );
        // Standard: SVC-001 ERROR.
        let findings = lint_with(src, ServicesProfile::Standard);
        let svc1 = findings.iter().find(|f| f.rule_id == "BF-SVC-001").unwrap();
        assert_eq!(svc1.severity, crate::abt::LintSeverity::Error);
        assert!(fires(&findings, "BF-SVC-004"));
    }

    #[test]
    fn sec001_detects_missing_ability_for_dod_services() {
        // DoD: BF-SEC-001 detects a missing ability for each
        // named service whose DB entry declares requirements.
        // (pipe/random/mqueue/devc-pty correctly require none —
        // see audit deviation; their entry presence is asserted
        // in capabilities.rs.)
        let cases: &[(&str, &str)] = &[
            // (executable, declared-but-insufficient known ability)
            ("io-sock", "diskaccess"),
            ("slogger2", "io_net"),
            ("io-blk", "io_net"),
            ("sshd", "diskaccess"),
            ("pci-server", "io_net"),
        ];
        for (exe, declared) in cases {
            let src = format!("[image]\n${{QNX_TARGET}}/usr/bin/{exe} [abilities={declared}]\n");
            let findings = lint(&src);
            assert!(
                fires(&findings, "BF-SEC-001"),
                "{exe} must trip BF-SEC-001; got {:?}",
                findings.iter().map(|f| f.rule_id).collect::<Vec<_>>()
            );
        }
        // Zero-requirement services: no SEC-001 (nothing required).
        for exe in ["pipe", "random", "mqueue", "devc-pty"] {
            let src = format!("[image]\n${{QNX_TARGET}}/usr/bin/{exe} [abilities=diskaccess]\n");
            let findings = lint(&src);
            assert!(
                !fires(&findings, "BF-SEC-001"),
                "{exe} requires no abilities; SEC-001 must not fire"
            );
        }
    }

    #[test]
    fn sec001_fix_snippet_names_missing_ability() {
        let findings = lint("[image]\n${QNX_TARGET}/io-sock [abilities=io_net]\n");
        let f = findings.iter().find(|f| f.rule_id == "BF-SEC-001").unwrap();
        let fix = f.fix_snippet.as_deref().unwrap_or("");
        assert!(fix.contains("abilities="), "{fix}");
        assert!(
            fix.contains("net_config") || fix.contains("net_control"),
            "{fix}"
        );
    }
}
