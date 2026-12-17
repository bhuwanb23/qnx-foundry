//! Build-system detection and QNX build planning.
//!
//! One plan shape for CMake, Meson, Autotools, plain Make, and a direct
//! `qcc` call. The port loop only ever sees a [`BuildPlan`].
//!
//! The plans are constructed from documented command shapes. They are not
//! yet proven against a real SDP build (gate Q1 is open).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::compiler::Toolchain;
use crate::proc::CommandSpec;

/// Detected build system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildSystem {
    /// `CMakeLists.txt`
    Cmake,
    /// `meson.build`
    Meson,
    /// `configure` or `configure.ac`
    Autotools,
    /// `Makefile`, `makefile`, or `GNUmakefile`
    Make,
    /// Nothing recognised; call `qcc` directly.
    Direct,
}

impl BuildSystem {
    /// Lowercase name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            BuildSystem::Cmake => "cmake",
            BuildSystem::Meson => "meson",
            BuildSystem::Autotools => "autotools",
            BuildSystem::Make => "make",
            BuildSystem::Direct => "direct",
        }
    }

    /// Parses a CLI/report name (spec 16.4.1 `--build-system`
    /// override). Case-insensitive; accepts `gnumake` for Make and
    /// `autoconf` for Autotools. Returns `None` for unknown names.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "cmake" => Some(BuildSystem::Cmake),
            "meson" => Some(BuildSystem::Meson),
            "autotools" | "autoconf" => Some(BuildSystem::Autotools),
            "make" | "gnumake" => Some(BuildSystem::Make),
            "direct" => Some(BuildSystem::Direct),
            _ => None,
        }
    }

    /// Every accepted `--build-system` spelling, for help/errors.
    pub const NAMES: [&str; 5] = ["cmake", "meson", "autotools", "make", "direct"];
}

/// Detects the build system at `root`.
pub fn detect(root: &Path) -> BuildSystem {
    if root.join("CMakeLists.txt").is_file() {
        BuildSystem::Cmake
    } else if root.join("meson.build").is_file() {
        BuildSystem::Meson
    } else if root.join("configure").is_file() || root.join("configure.ac").is_file() {
        BuildSystem::Autotools
    } else if ["Makefile", "makefile", "GNUmakefile"]
        .iter()
        .any(|name| root.join(name).is_file())
    {
        BuildSystem::Make
    } else {
        BuildSystem::Direct
    }
}

/// The commands that configure and build a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildPlan {
    /// Detected system.
    pub system: BuildSystem,
    /// Configure step, when the system has one.
    pub configure: Option<CommandSpec>,
    /// Build step.
    pub build: CommandSpec,
    /// Human notes: what the caller still has to provide.
    pub notes: Vec<String>,
}

/// Creates a plan for `system`.
///
/// `build_dir` is where generated files go; it is created by the caller.
pub fn plan(
    system: BuildSystem,
    toolchain: &Toolchain,
    root: &Path,
    build_dir: &Path,
    jobs: usize,
) -> BuildPlan {
    let jobs = jobs.max(1).to_string();
    let jobs_arg = format!("-j{jobs}");

    match system {
        BuildSystem::Cmake => {
            let toolchain_file = build_dir.join("qnx-toolchain.cmake");
            let configure = CommandSpec::new("cmake")
                .arg("-S")
                .arg_path(root)
                .arg("-B")
                .arg_path(build_dir)
                .arg(format!(
                    "-DCMAKE_TOOLCHAIN_FILE={}",
                    toolchain_file.display()
                ))
                .arg("-DCMAKE_BUILD_TYPE=Release");
            let build = CommandSpec::new("cmake")
                .arg("--build")
                .arg_path(build_dir)
                .arg(format!("--parallel={jobs}"));
            BuildPlan {
                system,
                configure: Some(configure),
                build,
                notes: vec![
                    format!(
                        "toolchain file must exist at {} (see cmake_toolchain_file)",
                        toolchain_file.display()
                    ),
                    "source the QNX SDP environment so QNX_TARGET is set".to_string(),
                ],
            }
        }
        BuildSystem::Meson => {
            let cross_file = build_dir.join("qnx-cross.ini");
            let configure = CommandSpec::new("meson")
                .arg("setup")
                .arg_path(build_dir)
                .arg_path(root)
                .arg("--cross-file")
                .arg_path(&cross_file);
            let build = CommandSpec::new("meson")
                .arg("compile")
                .arg("-C")
                .arg_path(build_dir);
            BuildPlan {
                system,
                configure: Some(configure),
                build,
                notes: vec![
                    format!("meson cross file expected at {}", cross_file.display()),
                    "meson support is planned; the cross file is generated in Phase 5".to_string(),
                ],
            }
        }
        BuildSystem::Autotools => {
            let configure = CommandSpec::new("sh")
                .arg("./configure")
                .arg(format!("--host={}", toolchain.autotools_host()))
                .arg(format!("CC={}", toolchain.qcc.display()))
                .arg("CXX=q++")
                .cwd(root);
            let build = CommandSpec::new("make").arg(&jobs_arg).cwd(root);
            BuildPlan {
                system,
                configure: Some(configure),
                build,
                notes: vec![format!(
                    "--host={} is the default QNX tuple; check it against your qcc -V output",
                    toolchain.autotools_host()
                )],
            }
        }
        BuildSystem::Make => {
            let build = CommandSpec::new("make")
                .arg(&jobs_arg)
                .env("CC", toolchain.qcc.display().to_string())
                .env("CXX", "q++")
                .env("AR", format!("{}-ar", toolchain.target_prefix()))
                .cwd(root);
            BuildPlan {
                system,
                configure: None,
                build,
                notes: vec!["the Makefile must use $(CC) and $(CXX), not hardcoded gcc".to_string()],
            }
        }
        BuildSystem::Direct => BuildPlan {
            system,
            configure: None,
            build: toolchain.command(&[]),
            notes: vec![
                "no build system found; pass source files and flags explicitly".to_string(),
            ],
        },
    }
}

/// Writes a CMake toolchain file for QNX.
pub fn write_cmake_toolchain(
    path: &Path,
    toolchain: &Toolchain,
    target_dir: Option<&Path>,
) -> Result<()> {
    let contents = cmake_toolchain_file(toolchain, target_dir);
    if path.is_dir() {
        bail!("toolchain path {} is a directory", path.display());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, contents)?;
    Ok(())
}

/// Renders the CMake toolchain file contents for QNX.
pub fn cmake_toolchain_file(toolchain: &Toolchain, target_dir: Option<&Path>) -> String {
    let sysroot = target_dir
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "$ENV{QNX_TARGET}".to_string());
    format!(
        r#"# Generated by QNX Foundry. QNX 8.0 cross-compilation for CMake.
# Requires the QNX SDP environment to be sourced (QNX_HOST, QNX_TARGET).
set(CMAKE_SYSTEM_NAME QNX)
set(CMAKE_SYSTEM_PROCESSOR {processor})

set(CMAKE_C_COMPILER {qcc})
set(CMAKE_CXX_COMPILER q++)
set(CMAKE_AR {prefix}-ar)
set(CMAKE_RANLIB {prefix}-ranlib)
set(CMAKE_STRIP {prefix}-strip)

set(CMAKE_SYSROOT "{sysroot}")
set(CMAKE_FIND_ROOT_PATH "{sysroot}")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)

# qcc selects the target with -V; make CMake pass it for every compile.
add_compile_options({flag})
"#,
        processor = match toolchain.arch {
            crate::config::Arch::X86_64 => "x86_64",
            crate::config::Arch::Aarch64 => "aarch64",
        },
        qcc = toolchain.qcc.display(),
        prefix = toolchain.target_prefix(),
        flag = toolchain.target_flag(),
    )
}

/// Default build directory inside a project.
pub fn build_dir(root: &Path) -> PathBuf {
    root.join("build").join("qnx")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Arch;

    fn toolchain() -> Toolchain {
        Toolchain::new("/opt/qnx/host/usr/bin/qcc", Arch::X86_64)
    }

    #[test]
    fn detects_cmake() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("CMakeLists.txt"), "").unwrap();
        assert_eq!(detect(dir.path()), BuildSystem::Cmake);
    }

    #[test]
    fn detects_meson() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("meson.build"), "").unwrap();
        assert_eq!(detect(dir.path()), BuildSystem::Meson);
    }

    #[test]
    fn detects_autotools_from_configure() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("configure"), "#!/bin/sh\n").unwrap();
        assert_eq!(detect(dir.path()), BuildSystem::Autotools);
    }

    #[test]
    fn detects_make_and_direct_fallback() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Makefile"), "").unwrap();
        assert_eq!(detect(dir.path()), BuildSystem::Make);

        let empty = tempfile::tempdir().unwrap();
        assert_eq!(detect(empty.path()), BuildSystem::Direct);
    }

    #[test]
    fn cmake_plan_passes_toolchain_file() {
        let dir = tempfile::tempdir().unwrap();
        let bc = build_dir(dir.path());
        let plan = plan(BuildSystem::Cmake, &toolchain(), dir.path(), &bc, 4);
        let configure = plan.configure.expect("configure step");
        assert!(configure.display().contains("CMAKE_TOOLCHAIN_FILE"));
        assert!(plan.build.display().contains("--parallel=4"));
    }

    #[test]
    fn make_plan_sets_qnx_tools_in_environment() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(
            BuildSystem::Make,
            &toolchain(),
            dir.path(),
            &build_dir(dir.path()),
            8,
        );
        assert!(plan.configure.is_none());
        assert!(plan
            .build
            .env
            .contains(&("CC".to_string(), "/opt/qnx/host/usr/bin/qcc".to_string())));
        assert!(plan.build.args.contains(&"-j8".to_string()));
    }

    #[test]
    fn autotools_plan_uses_configure_and_host_tuple() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(
            BuildSystem::Autotools,
            &toolchain(),
            dir.path(),
            &build_dir(dir.path()),
            2,
        );
        let configure = plan.configure.expect("configure step");
        assert!(configure.display().contains("--host=x86_64-pc-qnx"));
    }

    #[test]
    fn direct_plan_is_a_bare_qcc_command() {
        let dir = tempfile::tempdir().unwrap();
        let plan = plan(
            BuildSystem::Direct,
            &toolchain(),
            dir.path(),
            &build_dir(dir.path()),
            1,
        );
        assert_eq!(plan.build.args, vec!["-Vgcc_ntox86_64".to_string()]);
    }

    #[test]
    fn toolchain_file_mentions_qnx_and_target_flag() {
        let text = cmake_toolchain_file(&toolchain(), Some(Path::new("/opt/qnx/target")));
        assert!(text.contains("CMAKE_SYSTEM_NAME QNX"));
        assert!(text.contains("-Vgcc_ntox86_64"));
        assert!(text.contains("/opt/qnx/target"));
    }

    #[test]
    fn toolchain_file_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cmake").join("qnx-toolchain.cmake");
        write_cmake_toolchain(&path, &toolchain(), None).unwrap();
        assert!(path.is_file());
    }
}
