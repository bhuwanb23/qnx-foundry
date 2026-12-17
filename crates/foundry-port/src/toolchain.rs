//! Stage 4 — toolchain configuration generation (§5.6).
//!
//! Before the first build attempt the pipeline writes whatever the
//! detected build system needs to cross-compile for QNX: a CMake
//! toolchain file (§5.6.2), a Meson cross file (§5.6.3), Autotools
//! environment variables and configure flags (§5.6.4), or Make
//! environment injection (§5.6.5). Everything is derived from the
//! located [`Toolchain`] and the Stage 3 detection — never a fixed
//! template copied blindly (§5.6.2's rationale).
//!
//! §5.6.6 pre-build fixes are computed here but only *recorded*:
//! fixes the toolchain config can carry (Threads shim, `-lsocket`,
//! flag injection) are `AppliedViaToolchain`; fixes that must edit
//! sources (version bump, `find_package(Threads)` removal, link-line
//! stripping) stay `PendingStage8` for the AST patcher (§5.10).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use foundry_core::buildsys::{self, BuildSystem};
use foundry_core::compiler::Toolchain;
use foundry_core::config::{Arch, Config};
use foundry_core::proc::{CommandSpec, Runner};

use crate::detect::{CmakeAnalysis, CmakeIssueKind, DetectionReport};
use crate::state::{FixStrategy, PrebuildFix, PrebuildFixStatus};

/// Environment variables and configure flags for the env-driven
/// build systems (Autotools, Make), from §5.6.4/§5.6.5.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildEnvironment {
    /// `(name, value)` pairs to set on configure/build specs.
    pub env: Vec<(String, String)>,
    /// Flags appended to the Autotools `configure` invocation.
    pub configure_flags: Vec<String>,
    /// Human-readable notes for the report.
    pub notes: Vec<String>,
}

impl BuildEnvironment {
    /// Applies every variable to a command spec.
    pub fn apply(&self, mut spec: CommandSpec) -> CommandSpec {
        for (key, value) in &self.env {
            spec = spec.env(key.clone(), value.clone());
        }
        spec
    }

    fn set(&mut self, key: &str, value: impl Into<String>) {
        self.env.push((key.into(), value.into()));
    }
}

/// What Stage 4 produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainOutcome {
    /// Build directory inside the clone (`<repo>/build/qnx`).
    pub build_dir: PathBuf,
    /// Generated config file path (CMake toolchain / Meson cross).
    pub config_file: Option<PathBuf>,
    /// Environment for env-driven systems (empty for CMake/Meson).
    pub environment: BuildEnvironment,
}

/// Sysroot subdirectory name per architecture (`$QNX_TARGET/<dir>`).
fn arch_sysroot_dir(arch: Arch) -> &'static str {
    match arch {
        Arch::X86_64 => "x86_64",
        Arch::Aarch64 => "aarch64le",
    }
}

/// Resolves the QNX sysroot from config/env (for cross files and
/// pkg-config paths). Falls back to a conventional placeholder when
/// neither is configured; the SDP env is normally sourced by the
/// time Stage 4 runs (Stage 1 already required a working `qcc`).
fn sysroot(config: &Config, arch: Arch) -> PathBuf {
    if let Some(target) = &config.qnx.target_dir {
        return target.join(arch_sysroot_dir(arch));
    }
    if let Ok(target) = std::env::var("QNX_TARGET") {
        if !target.is_empty() {
            return PathBuf::from(target).join(arch_sysroot_dir(arch));
        }
    }
    PathBuf::from("/usr/qnx/target").join(arch_sysroot_dir(arch))
}

/// Sibling `q++` path for a located `qcc` (same directory, same
/// `.exe` convention on Windows).
fn sibling_cpp(qcc: &Path) -> PathBuf {
    let name = match qcc.file_name().and_then(|n| n.to_str()) {
        Some(n) if n.contains('.') => "q++.exe",
        _ => "q++",
    };
    match qcc.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Runs Stage 4 for the detected system (§5.6).
pub async fn configure_toolchain(
    repo: &Path,
    detection: &DetectionReport,
    toolchain: &Toolchain,
    config: &Config,
    runner: &dyn Runner,
) -> Result<ToolchainOutcome> {
    let build_dir = buildsys::build_dir(repo);
    match detection.system() {
        BuildSystem::Cmake => {
            std::fs::create_dir_all(&build_dir)
                .with_context(|| format!("could not create {}", build_dir.display()))?;
            let path = build_dir.join("qnx-toolchain.cmake");
            let sysroot_dir = sysroot(config, toolchain.arch);
            buildsys::write_cmake_toolchain(&path, toolchain, Some(&sysroot_dir))?;
            // Append the §5.6.2 pre-emptive section.
            let mut contents = std::fs::read_to_string(&path)
                .with_context(|| format!("could not read back {}", path.display()))?;
            contents.push_str(&cmake_preemptive_section(detection.cmake_analysis.as_ref()));
            std::fs::write(&path, contents)
                .with_context(|| format!("could not extend {}", path.display()))?;
            Ok(ToolchainOutcome {
                build_dir,
                config_file: Some(path),
                environment: BuildEnvironment::default(),
            })
        }
        BuildSystem::Meson => {
            std::fs::create_dir_all(&build_dir)
                .with_context(|| format!("could not create {}", build_dir.display()))?;
            let path = build_dir.join("qnx-cross.ini");
            let contents = meson_cross_file(toolchain, config);
            std::fs::write(&path, contents)
                .with_context(|| format!("could not write {}", path.display()))?;
            Ok(ToolchainOutcome {
                build_dir,
                config_file: Some(path),
                environment: BuildEnvironment::default(),
            })
        }
        BuildSystem::Autotools => {
            let mut env = BuildEnvironment::default();
            let prefix = toolchain.target_prefix();
            env.set(
                "CC",
                format!("{} {}", toolchain.qcc.display(), toolchain.target_flag()),
            );
            env.set(
                "CXX",
                format!(
                    "{} {}",
                    sibling_cpp(&toolchain.qcc).display(),
                    toolchain.target_flag()
                ),
            );
            env.set("AR", format!("{prefix}-ar"));
            env.set("RANLIB", format!("{prefix}-ranlib"));
            env.set("STRIP", format!("{prefix}-strip"));
            let root = sysroot(config, toolchain.arch);
            env.set("PKG_CONFIG_SYSROOT_DIR", root.display().to_string());
            let pkgdir = root.join("usr/lib/pkgconfig");
            if pkgdir.is_dir() {
                env.set("PKG_CONFIG_PATH", pkgdir.display().to_string());
            }
            env.configure_flags
                .push(format!("--host={}", toolchain.autotools_host()));
            env.configure_flags.push("--prefix=/usr".into());
            match probe_host_triple(runner).await {
                Some(triple) => env
                    .configure_flags
                    .push(format!("--build={triple}")),
                None => env.notes.push(
                    "could not probe the host triple (gcc -dumpmachine); \
                     --build omitted from configure flags"
                        .into(),
                ),
            }
            Ok(ToolchainOutcome {
                build_dir,
                config_file: None,
                environment: env,
            })
        }
        BuildSystem::Make => {
            let mut env = BuildEnvironment::default();
            let prefix = toolchain.target_prefix();
            env.set("CC", toolchain.qcc.display().to_string());
            env.set("CXX", sibling_cpp(&toolchain.qcc).display().to_string());
            env.set("AR", format!("{prefix}-ar"));
            env.set("RANLIB", format!("{prefix}-ranlib"));
            env.set("STRIP", format!("{prefix}-strip"));
            env.set("CFLAGS", "-D_QNX_SOURCE");
            env.set("CXXFLAGS", "-D_QNX_SOURCE");
            env.set("LDFLAGS", "-lsocket");
            env.set(
                "DESTDIR",
                build_dir.join("destdir").display().to_string(),
            );
            env.notes
                .push("toolchain injected via environment variables (§5.6.5)".into());
            Ok(ToolchainOutcome {
                build_dir,
                config_file: None,
                environment: env,
            })
        }
        BuildSystem::Direct => Ok(ToolchainOutcome {
            build_dir,
            config_file: None,
            environment: BuildEnvironment::default(),
        }),
    }
}

/// `gcc -dumpmachine` for the Autotools `--build` triple (§5.6.4).
/// `None` when gcc is unavailable — the flag is then omitted.
async fn probe_host_triple(runner: &dyn Runner) -> Option<String> {
    let spec = CommandSpec::new("gcc")
        .arg("-dumpmachine")
        .timeout_secs(10);
    let output = runner.run(&spec).await.ok()?;
    if !output.success() {
        return None;
    }
    let triple = output.stdout.trim();
    (!triple.is_empty()).then(|| triple.to_string())
}

/// The §5.6.2 pre-emptive appendix appended to the generated CMake
/// toolchain file (the core template in `buildsys` carries the rest).
pub fn cmake_preemptive_section(analysis: Option<&CmakeAnalysis>) -> String {
    let mut out = String::from(
        "\n# --- Pre-emptive QNX adjustments by foundry port (Stage 4, §5.6.2) ---\n\
         # QNX has POSIX threads in libc: never search for or link a threads package.\n\
         set(CMAKE_THREAD_LIBS_INIT \"\")\n\
         set(Threads_FOUND TRUE)\n\
         # QNX networking lives in libsocket.\n\
         if(COMMAND add_link_options)\n\
         \x20 add_link_options(-lsocket)\n\
         endif()\n",
    );
    if let Some(analysis) = analysis {
        out.push_str("# Detected in CMakeLists.txt (§5.5.5):\n");
        for issue in &analysis.issues {
            out.push_str(&format!(
                "#   line {}: {}\n",
                issue.line, issue.text
            ));
        }
        let strip: Vec<&'static str> = [
            (CmakeIssueKind::PthreadLink, "-lpthread"),
            (CmakeIssueKind::RtLink, "-lrt"),
            (CmakeIssueKind::DlLink, "-ldl"),
        ]
        .into_iter()
        .filter(|(kind, _)| analysis.issues.iter().any(|i| i.kind == *kind))
        .map(|(_, lib)| lib)
        .collect();
        if !strip.is_empty() {
            out.push_str(&format!(
                "# Linux-only libraries to strip at Stage 8: {}\n",
                strip.join(" ")
            ));
        }
    }
    out
}

/// The Meson cross file (§5.6.3).
pub fn meson_cross_file(toolchain: &Toolchain, config: &Config) -> String {
    let prefix = toolchain.target_prefix();
    let flag = toolchain.target_flag();
    let cpu = match toolchain.arch {
        Arch::X86_64 => "x86_64",
        Arch::Aarch64 => "aarch64",
    };
    let root = sysroot(config, toolchain.arch);
    format!(
        "# Generated by QNX Foundry (foundry port Stage 4, §5.6.3).\n\
         [binaries]\n\
         c = ['{}', '{}']\n\
         cpp = ['{}', '{}']\n\
         ar = '{}-ar'\n\
         strip = '{}-strip'\n\
         ranlib = '{}-ranlib'\n\
         \n\
         [host_machine]\n\
         system = 'qnx'\n\
         cpu_family = '{}'\n\
         cpu = '{}'\n\
         endian = 'little'\n\
         \n\
         [properties]\n\
         sysroot = '{}'\n\
         \n\
         [built-in options]\n\
         link_args = ['-lsocket']\n",
        toolchain.qcc.display(),
        flag,
        sibling_cpp(&toolchain.qcc).display(),
        flag,
        prefix,
        prefix,
        prefix,
        cpu,
        cpu,
        root.display(),
    )
}

/// Computes the §5.6.6 pre-build fix list from detection + strategy.
///
/// Record-only handling (see module docs): toolchain-carried fixes
/// are marked `AppliedViaToolchain`, source edits `PendingStage8`.
pub fn plan_prebuild_fixes(
    detection: &DetectionReport,
    strategy: FixStrategy,
) -> Vec<PrebuildFix> {
    let mut fixes: Vec<PrebuildFix> = Vec::new();
    fn applied(fixes: &mut Vec<PrebuildFix>, description: String) {
        fixes.push(PrebuildFix {
            description,
            status: PrebuildFixStatus::AppliedViaToolchain,
        });
    }
    fn pending(fixes: &mut Vec<PrebuildFix>, description: String) {
        fixes.push(PrebuildFix {
            description,
            status: PrebuildFixStatus::PendingStage8,
        });
    }

    match detection.system() {
        BuildSystem::Cmake => {
            applied(&mut fixes,
                "Generated QNX toolchain file injected via -DCMAKE_TOOLCHAIN_FILE \
                 (CMakeLists.txt untouched)"
                    .into(),
            );
            applied(&mut fixes,
                "Threads shim in toolchain file (CMAKE_THREAD_LIBS_INIT=\"\", Threads_FOUND=TRUE)"
                    .into(),
            );
            applied(&mut fixes, "-lsocket added to default link options in toolchain file".into());
            if let Some(analysis) = &detection.cmake_analysis {
                if analysis.needs_version_bump {
                    pending(&mut fixes, format!(
                        "Bump cmake_minimum_required to 3.21 (detected {})",
                        analysis.min_version.as_deref().unwrap_or("unknown")
                    ));
                }
                let has = |kind: CmakeIssueKind| analysis.issues.iter().any(|i| i.kind == kind);
                if has(CmakeIssueKind::FindPackageThreads) {
                    pending(&mut fixes,
                        "Remove find_package(Threads REQUIRED) from CMakeLists.txt"
                            .into(),
                    );
                }
                for (kind, lib) in [
                    (CmakeIssueKind::PthreadLink, "-lpthread"),
                    (CmakeIssueKind::RtLink, "-lrt"),
                    (CmakeIssueKind::DlLink, "-ldl"),
                ] {
                    if has(kind) {
                        pending(&mut fixes, format!("Remove {lib} from target_link_libraries"));
                    }
                }
                if has(CmakeIssueKind::LinuxDefine) {
                    pending(&mut fixes, "Replace __linux__ defines with QNX guards".into());
                }
                if has(CmakeIssueKind::ProcPath) {
                    pending(&mut fixes, "Replace hardcoded /proc/ paths (absent on QNX)".into());
                }
            }
        }
        BuildSystem::Meson => {
            applied(&mut fixes, "Generated Meson cross file passed via --cross-file".into());
            applied(&mut fixes, "-lsocket in cross-file built-in link_args".into());
        }
        BuildSystem::Autotools => {
            applied(&mut fixes,
                "CC/CXX/AR/RANLIB/STRIP + pkg-config sysroot injected via environment"
                    .into(),
            );
            applied(&mut fixes, "configure --host=<qnx-triple> --prefix=/usr".into());
        }
        BuildSystem::Make => {
            applied(&mut fixes, "CC/CXX/AR/RANLIB/STRIP + -D_QNX_SOURCE + -lsocket injected via environment".into());
            if detection
                .primary
                .notes
                .iter()
                .any(|n| n.contains("hardcodes gcc"))
            {
                pending(&mut fixes,
                    "Makefile hardcodes gcc/cc; rewrite compiler assignments (Stage 8)"
                        .into(),
                );
            }
        }
        BuildSystem::Direct => {
            applied(&mut fixes, "qcc invoked with target -V flag and explicit -lsocket".into());
        }
    }

    if strategy == FixStrategy::Shim {
        // Spec 16.4.2: never inject libqnxcompat into a project that
        // already ships its own QNX compatibility equivalents
        // (existing qnxcompat/qnx_compat files) - duplicate shim
        // symbols would break the link.
        let already_has_compat = detection.existing_qnx_files.iter().any(|p| {
            let l = p.to_lowercase();
            l.contains("qnxcompat") || l.contains("qnx_compat")
        });
        if already_has_compat {
            applied(&mut fixes,
                "libqnxcompat link skipped: project already provides QNX compatibility equivalents"
                    .into(),
            );
        } else {
            pending(&mut fixes,
                "Link libqnxcompat (shim mode) instead of patching call sites".into(),
            );
        }
    }
    fixes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::detect_build_systems;
    use std::collections::HashMap;

    fn test_toolchain() -> Toolchain {
        Toolchain::new("/opt/qnx/host/usr/bin/qcc", Arch::X86_64)
    }

    fn write(dir: &Path, rel: &str, contents: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn cmake_preemptive_section_carries_shims_and_issues() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.14)\nproject(d)\nfind_package(Threads REQUIRED)\ntarget_link_libraries(d -lpthread -lrt)\n",
        );
        let detection = detect_build_systems(tmp.path());
        let section = cmake_preemptive_section(detection.cmake_analysis.as_ref());
        assert!(section.contains("CMAKE_THREAD_LIBS_INIT"), "{section}");
        assert!(section.contains("Threads_FOUND TRUE"), "{section}");
        assert!(section.contains("-lsocket"), "{section}");
        assert!(section.contains("line 3"), "{section}");
        assert!(section.contains("-lpthread -lrt"), "{section}");
    }

    #[test]
    fn meson_cross_file_shape() {
        let config = Config::default();
        let text = meson_cross_file(&test_toolchain(), &config);
        assert!(text.contains("[binaries]"), "{text}");
        assert!(text.contains("'-Vgcc_ntox86_64'"), "{text}");
        assert!(text.contains("ntox86_64-ar"), "{text}");
        assert!(text.contains("system = 'qnx'"), "{text}");
        assert!(text.contains("cpu_family = 'x86_64'"), "{text}");
        assert!(text.contains("endian = 'little'"), "{text}");
        assert!(text.contains("link_args = ['-lsocket']"), "{text}");
    }

    #[test]
    fn aarch64_toolchain_uses_le_target() {
        let tc = Toolchain::new("/opt/qnx/host/usr/bin/qcc", Arch::Aarch64);
        let config = Config::default();
        let text = meson_cross_file(&tc, &config);
        assert!(text.contains("-Vgcc_ntoaarch64le"), "{text}");
        assert!(text.contains("cpu_family = 'aarch64'"), "{text}");
        assert!(text.contains("ntoaarch64le-ar"), "{text}");
    }

    #[test]
    fn prebuild_fixes_split_applied_and_pending() {
        let tmp = tempfile::tempdir().unwrap();
        write(
            tmp.path(),
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.14)\nproject(d)\nfind_package(Threads REQUIRED)\ntarget_link_libraries(d -lpthread)\nadd_compile_definitions(__linux__)\n",
        );
        let detection = detect_build_systems(tmp.path());
        let fixes = plan_prebuild_fixes(&detection, FixStrategy::Patch);
        let applied: Vec<_> = fixes
            .iter()
            .filter(|f| f.status == PrebuildFixStatus::AppliedViaToolchain)
            .collect();
        let pending: Vec<_> = fixes
            .iter()
            .filter(|f| f.status == PrebuildFixStatus::PendingStage8)
            .collect();
        assert!(applied.iter().any(|f| f.description.contains("-lsocket")), "{fixes:?}");
        assert!(applied.iter().any(|f| f.description.contains("Threads shim")), "{fixes:?}");
        assert!(pending.iter().any(|f| f.description.contains("3.21")), "{fixes:?}");
        assert!(pending.iter().any(|f| f.description.contains("find_package(Threads")), "{fixes:?}");
        assert!(pending.iter().any(|f| f.description.contains("-lpthread")), "{fixes:?}");
        assert!(pending.iter().any(|f| f.description.contains("__linux__")), "{fixes:?}");
    }

    #[test]
    fn shim_strategy_adds_libqnxcompat_pending_fix() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "CMakeLists.txt", "project(d)\n");
        let detection = detect_build_systems(tmp.path());
        let fixes = plan_prebuild_fixes(&detection, FixStrategy::Shim);
        assert!(fixes.iter().any(|f| f.description.contains("libqnxcompat")));
        let fixes = plan_prebuild_fixes(&detection, FixStrategy::Patch);
        assert!(!fixes.iter().any(|f| f.description.contains("libqnxcompat")));
    }

    #[test]
    fn shim_skips_libqnxcompat_when_project_ships_equivalents() {
        // Spec 16.4.2: a project already carrying qnxcompat files
        // must not get a second (duplicate-symbol) shim injected.
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "CMakeLists.txt", "project(d)\n");
        write(
            tmp.path(),
            "vendor/qnxcompat/compat.c",
            "#if defined(__QNX__)\nint foundry_compat;\n#endif\n",
        );
        let detection = detect_build_systems(tmp.path());
        assert!(
            detection
                .existing_qnx_files
                .iter()
                .any(|p| p.contains("qnxcompat")),
            "{:?}",
            detection.existing_qnx_files
        );
        let fixes = plan_prebuild_fixes(&detection, FixStrategy::Shim);
        assert!(
            fixes
                .iter()
                .any(|f| f.description.contains("libqnxcompat link skipped")),
            "{fixes:?}"
        );
        assert!(
            !fixes.iter().any(|f| f.status == PrebuildFixStatus::PendingStage8
                && f.description.contains("Link libqnxcompat")),
            "{fixes:?}"
        );
    }

    #[test]
    fn build_environment_apply_sets_vars() {
        let mut env = BuildEnvironment::default();
        env.set("CC", "qcc -Vgcc_ntox86_64");
        let spec = env.apply(CommandSpec::new("make"));
        let map: HashMap<&str, &str> = spec
            .env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(map.get("CC"), Some(&"qcc -Vgcc_ntox86_64"));
    }
}
