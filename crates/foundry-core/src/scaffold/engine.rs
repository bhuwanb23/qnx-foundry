//! Scaffold engine: embed templates, render with Tera, write files.
//!
//! Templates stay as readable files under `templates/` in the repo but
//! are embedded at build time with `include_str!`, so the binary works
//! outside the repo (spec 3.1.5, 3.8.1 step 5). Shared QEMU scripts live
//! in `templates/common/` and are included by each family template.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{BuildSystem, ScaffoldContext, TemplateKind};

/// One rendered file, ready to write.
#[derive(Debug, Clone)]
pub struct OutputFile {
    /// Path relative to the project root.
    pub rel: PathBuf,
    /// Rendered text (Unix line endings, trailing newline).
    pub text: String,
    /// Set the executable bit after writing (scripts).
    pub executable: bool,
    /// Short label for the success summary.
    pub label: String,
}

// --- Embedded template texts (repo layout: templates/<family>/...) ---
// include_str! paths are relative to this file:
// crates/foundry-core/src/scaffold/engine.rs -> ../../../../templates/...

const COMMON_QEMU_BOOT: &str = include_str!("../../../../templates/common/qemu-boot.sh");
const COMMON_QEMU_STOP: &str = include_str!("../../../../templates/common/qemu-stop.sh");
const COMMON_GITIGNORE: &str = include_str!("../../../../templates/common/gitignore");

const APP_MAIN: &str = include_str!("../../../../templates/app/src-main.c");
const APP_CMAKE: &str = include_str!("../../../../templates/app/CMakeLists.txt");
const APP_TOOLCHAIN: &str = include_str!("../../../../templates/app/toolchain-qnx.cmake");
const APP_MAKEFILE: &str = include_str!("../../../../templates/app/Makefile");
const APP_README: &str = include_str!("../../../../templates/app/README.md");
const APP_META: &str = include_str!("../../../../templates/app/foundry-scaffold.txt");

const RESMGR_MAIN: &str = include_str!("../../../../templates/resmgr/src-main.c");
const RESMGR_CMAKE: &str = include_str!("../../../../templates/resmgr/CMakeLists.txt");
const RESMGR_TOOLCHAIN: &str = include_str!("../../../../templates/resmgr/toolchain-qnx.cmake");
const RESMGR_MAKEFILE: &str = include_str!("../../../../templates/resmgr/Makefile");
const RESMGR_README: &str = include_str!("../../../../templates/resmgr/README.md");
const RESMGR_META: &str = include_str!("../../../../templates/resmgr/foundry-scaffold.txt");
const RESMGR_ATTR_H: &str = include_str!("../../../../templates/resmgr/src-attr.h");
const RESMGR_ATTR_C: &str = include_str!("../../../../templates/resmgr/src-attr.c");

const SERVICE_MAIN: &str = include_str!("../../../../templates/service/src-main.c");
const SERVICE_CLIENT: &str = include_str!("../../../../templates/service/client-main.c");
const SERVICE_SNIPPET: &str = include_str!("../../../../templates/service/buildfile-snippet.txt");
const SERVICE_CMAKE: &str = include_str!("../../../../templates/service/CMakeLists.txt");
const SERVICE_TOOLCHAIN: &str = include_str!("../../../../templates/service/toolchain-qnx.cmake");
const SERVICE_MAKEFILE: &str = include_str!("../../../../templates/service/Makefile");
const SERVICE_README: &str = include_str!("../../../../templates/service/README.md");
const SERVICE_META: &str = include_str!("../../../../templates/service/foundry-scaffold.txt");

const PORT_TOOLCHAIN: &str = include_str!("../../../../templates/port/toolchain-qnx.cmake");
const PORT_PORTING: &str = include_str!("../../../../templates/port/PORTING.md");
const PORT_CMAKE: &str = include_str!("../../../../templates/port/CMakeLists.txt");
const PORT_MAKEFILE: &str = include_str!("../../../../templates/port/Makefile");
const PORT_MAKE_VARS: &str = include_str!("../../../../templates/port/qnx-vars.mk");
const PORT_CONFIGURE_QNX: &str = include_str!("../../../../templates/port/configure-qnx.sh");
const PORT_QNX_ENV: &str = include_str!("../../../../templates/port/qnx-env.sh");
const PORT_MESON_CROSS: &str = include_str!("../../../../templates/port/meson-cross.ini");
const PORT_MESON_SETUP: &str = include_str!("../../../../templates/port/meson-setup-qnx.sh");
const PORT_QEMU_BUILD_TEST: &str =
    include_str!("../../../../templates/port/qemu-build-and-test.sh");
const PORT_README: &str = include_str!("../../../../templates/port/README.md");
const PORT_META: &str = include_str!("../../../../templates/port/foundry-scaffold.txt");

/// Builds a Tera instance with common + family templates registered.
fn build_tera(ctx: &ScaffoldContext) -> Result<tera::Tera> {
    let mut tera = tera::Tera::default();
    tera.add_raw_template("common/qemu-boot.sh", COMMON_QEMU_BOOT)?;
    tera.add_raw_template("common/qemu-stop.sh", COMMON_QEMU_STOP)?;
    tera.add_raw_template("common/gitignore", COMMON_GITIGNORE)?;
    match ctx.kind {
        TemplateKind::App => {
            tera.add_raw_template("app/src/main.c", APP_MAIN)?;
            tera.add_raw_template("app/CMakeLists.txt", APP_CMAKE)?;
            tera.add_raw_template("app/cmake/toolchain-qnx.cmake", APP_TOOLCHAIN)?;
            tera.add_raw_template("app/Makefile", APP_MAKEFILE)?;
            tera.add_raw_template("app/README.md", APP_README)?;
            tera.add_raw_template("app/foundry-scaffold.txt", APP_META)?;
        }
        TemplateKind::Resmgr => {
            tera.add_raw_template("resmgr/src/main.c", RESMGR_MAIN)?;
            tera.add_raw_template("resmgr/CMakeLists.txt", RESMGR_CMAKE)?;
            tera.add_raw_template("resmgr/cmake/toolchain-qnx.cmake", RESMGR_TOOLCHAIN)?;
            tera.add_raw_template("resmgr/Makefile", RESMGR_MAKEFILE)?;
            tera.add_raw_template("resmgr/README.md", RESMGR_README)?;
            tera.add_raw_template("resmgr/foundry-scaffold.txt", RESMGR_META)?;
            tera.add_raw_template("resmgr/src/attr.h", RESMGR_ATTR_H)?;
            tera.add_raw_template("resmgr/src/attr.c", RESMGR_ATTR_C)?;
        }
        TemplateKind::Service => {
            tera.add_raw_template("service/src/main.c", SERVICE_MAIN)?;
            tera.add_raw_template("service/client/main.c", SERVICE_CLIENT)?;
            tera.add_raw_template("service/buildfile-snippet.txt", SERVICE_SNIPPET)?;
            tera.add_raw_template("service/CMakeLists.txt", SERVICE_CMAKE)?;
            tera.add_raw_template("service/cmake/toolchain-qnx.cmake", SERVICE_TOOLCHAIN)?;
            tera.add_raw_template("service/Makefile", SERVICE_MAKEFILE)?;
            tera.add_raw_template("service/README.md", SERVICE_README)?;
            tera.add_raw_template("service/foundry-scaffold.txt", SERVICE_META)?;
        }
        TemplateKind::Port => {
            tera.add_raw_template("port/PORTING.md", PORT_PORTING)?;
            tera.add_raw_template("port/cmake/toolchain-qnx.cmake", PORT_TOOLCHAIN)?;
            tera.add_raw_template("port/CMakeLists.txt", PORT_CMAKE)?;
            tera.add_raw_template("port/Makefile", PORT_MAKEFILE)?;
            tera.add_raw_template("port/make/qnx-vars.mk", PORT_MAKE_VARS)?;
            tera.add_raw_template("port/scripts/configure-qnx.sh", PORT_CONFIGURE_QNX)?;
            tera.add_raw_template("port/scripts/qnx-env.sh", PORT_QNX_ENV)?;
            tera.add_raw_template("port/meson/cross-qnx.ini", PORT_MESON_CROSS)?;
            tera.add_raw_template("port/scripts/meson-setup-qnx.sh", PORT_MESON_SETUP)?;
            tera.add_raw_template("port/scripts/qemu-build-and-test.sh", PORT_QEMU_BUILD_TEST)?;
            tera.add_raw_template("port/README.md", PORT_README)?;
            tera.add_raw_template("port/foundry-scaffold.txt", PORT_META)?;
        }
    }
    Ok(tera)
}

/// Renders every output file for `ctx` (no disk writes happen here).
///
/// `include_readme=false` skips the generated README (`--no-readme`).
/// Output file names may come from the context (spec 3.8.1 step 5c).
pub fn render_all(ctx: &ScaffoldContext, include_readme: bool) -> Result<Vec<OutputFile>> {
    let tera = build_tera(ctx)?;
    let tera_ctx = ctx.to_tera_context();
    let mut out: Vec<OutputFile> = Vec::new();
    let push = |out: &mut Vec<OutputFile>,
                tpl: &str,
                rel: &str,
                executable: bool,
                label: &str|
     -> Result<()> {
        let text = tera.render(tpl, &tera_ctx).map_err(|e| {
            anyhow::anyhow!(
                "could not render template '{tpl}': {e}; this is a foundry bug, please file an issue"
            )
        })?;
        out.push(OutputFile {
            rel: PathBuf::from(rel),
            text: normalize(&text),
            executable,
            label: label.to_string(),
        });
        Ok(())
    };

    match ctx.kind {
        TemplateKind::App => {
            push(
                &mut out,
                "app/src/main.c",
                "src/main.c",
                false,
                "Main source (QNX app with slogger2)",
            )?;
        }
        TemplateKind::Resmgr => {
            push(
                &mut out,
                "resmgr/src/main.c",
                "src/main.c",
                false,
                "Main source (QNX resmgr)",
            )?;
        }
        TemplateKind::Service => {
            push(
                &mut out,
                "service/src/main.c",
                "src/main.c",
                false,
                "Main source (QNX service)",
            )?;
            push(
                &mut out,
                "service/client/main.c",
                "client/main.c",
                false,
                "Client example (name_open/MsgSend)",
            )?;
            push(
                &mut out,
                "service/buildfile-snippet.txt",
                "buildfile-snippet.txt",
                false,
                "Buildfile autostart snippet",
            )?;
        }
        TemplateKind::Port => {
            push(
                &mut out,
                "port/PORTING.md",
                "PORTING.md",
                false,
                "Porting workbook (checklist, known issues, API table)",
            )?;
            push(
                &mut out,
                "port/cmake/toolchain-qnx.cmake",
                "cmake/toolchain-qnx.cmake",
                false,
                "QNX CMake toolchain file",
            )?;
            push(
                &mut out,
                "port/scripts/qemu-build-and-test.sh",
                "scripts/qemu-build-and-test.sh",
                true,
                "QEMU build-and-test script",
            )?;
        }
    }
    match ctx.build_system {
        BuildSystem::CMake => {
            if ctx.kind == TemplateKind::Port {
                // Port always renders its toolchain in the Port arm
                // above; here we only add the CMake wrapper. The
                // wrapper is keyed to the *upstream* build system:
                // cmake (or unknown) gets it, autotools/meson/make
                // get their own files below instead.
                if ctx.upstream_build_system.is_empty() || ctx.upstream_build_system == "cmake" {
                    push(
                        &mut out,
                        "port/CMakeLists.txt",
                        "CMakeLists.txt",
                        false,
                        "CMake wrapper for the upstream tree",
                    )?;
                }
            } else {
                let (cmake_tpl, toolchain_tpl, readme_prefix) = match ctx.kind {
                    TemplateKind::App => {
                        ("app/CMakeLists.txt", "app/cmake/toolchain-qnx.cmake", "app")
                    }
                    TemplateKind::Resmgr => (
                        "resmgr/CMakeLists.txt",
                        "resmgr/cmake/toolchain-qnx.cmake",
                        "resmgr",
                    ),
                    TemplateKind::Service => (
                        "service/CMakeLists.txt",
                        "service/cmake/toolchain-qnx.cmake",
                        "service",
                    ),
                    TemplateKind::Port => (
                        "port/CMakeLists.txt",
                        "port/cmake/toolchain-qnx.cmake",
                        "port",
                    ),
                };
                let _ = readme_prefix;
                push(
                    &mut out,
                    cmake_tpl,
                    "CMakeLists.txt",
                    false,
                    "CMake build configuration",
                )?;
                push(
                    &mut out,
                    toolchain_tpl,
                    "cmake/toolchain-qnx.cmake",
                    false,
                    "QNX CMake toolchain file",
                )?;
            }
        }
        BuildSystem::Make => {
            if ctx.kind == TemplateKind::Port {
                push(
                    &mut out,
                    "port/Makefile",
                    "Makefile",
                    false,
                    "Makefile wrapper (delegates to upstream/)",
                )?;
            } else {
                let makefile_tpl = match ctx.kind {
                    TemplateKind::App => "app/Makefile",
                    TemplateKind::Resmgr => "resmgr/Makefile",
                    TemplateKind::Service => "service/Makefile",
                    TemplateKind::Port => "port/Makefile",
                };
                push(&mut out, makefile_tpl, "Makefile", false, "Makefile (qcc)")?;
            }
        }
    }
    if ctx.kind == TemplateKind::Port {
        // Upstream-keyed integration files (spec 3.7.2). The
        // toolchain, PORTING.md and qemu-build-and-test.sh already
        // rendered above for every port.
        match ctx.upstream_build_system.as_str() {
            "autotools" => {
                push(
                    &mut out,
                    "port/scripts/configure-qnx.sh",
                    "scripts/configure-qnx.sh",
                    true,
                    "Autotools cross-configure script",
                )?;
                push(
                    &mut out,
                    "port/scripts/qnx-env.sh",
                    "scripts/qnx-env.sh",
                    false,
                    "QNX environment script",
                )?;
            }
            "meson" => {
                push(
                    &mut out,
                    "port/meson/cross-qnx.ini",
                    "meson/cross-qnx.ini",
                    false,
                    "Meson cross file for QNX",
                )?;
                push(
                    &mut out,
                    "port/scripts/meson-setup-qnx.sh",
                    "scripts/meson-setup-qnx.sh",
                    true,
                    "Meson setup script",
                )?;
                push(
                    &mut out,
                    "port/scripts/qnx-env.sh",
                    "scripts/qnx-env.sh",
                    false,
                    "QNX environment script",
                )?;
            }
            "make" => {
                push(
                    &mut out,
                    "port/make/qnx-vars.mk",
                    "make/qnx-vars.mk",
                    false,
                    "Make variable overrides (CC/CXX/AR/STRIP)",
                )?;
                push(
                    &mut out,
                    "port/scripts/qnx-env.sh",
                    "scripts/qnx-env.sh",
                    false,
                    "QNX environment script",
                )?;
            }
            _ => {}
        }
    }
    let meta_tpl = match ctx.kind {
        TemplateKind::App => "app/foundry-scaffold.txt",
        TemplateKind::Resmgr => "resmgr/foundry-scaffold.txt",
        TemplateKind::Service => "service/foundry-scaffold.txt",
        TemplateKind::Port => "port/foundry-scaffold.txt",
    };
    if ctx.kind == TemplateKind::Resmgr && ctx.with_attr {
        push(
            &mut out,
            "resmgr/src/attr.h",
            &format!("src/{}_attr.h", ctx.binary_name),
            false,
            "Attribute store header",
        )?;
        push(
            &mut out,
            "resmgr/src/attr.c",
            &format!("src/{}_attr.c", ctx.binary_name),
            false,
            "Attribute store",
        )?;
    }
    push(
        &mut out,
        meta_tpl,
        ".foundry-scaffold.txt",
        false,
        "Template version record",
    )?;
    push(
        &mut out,
        "common/gitignore",
        ".gitignore",
        false,
        ".gitignore",
    )?;
    // Shared scripts are rendered through the common templates directly.
    push(
        &mut out,
        "common/qemu-boot.sh",
        "scripts/qemu-boot.sh",
        true,
        "QEMU boot script",
    )?;
    push(
        &mut out,
        "common/qemu-stop.sh",
        "scripts/qemu-stop.sh",
        true,
        "QEMU stop script",
    )?;
    if include_readme {
        let readme_tpl = match ctx.kind {
            TemplateKind::App => "app/README.md",
            TemplateKind::Resmgr => "resmgr/README.md",
            TemplateKind::Service => "service/README.md",
            TemplateKind::Port => "port/README.md",
        };
        push(
            &mut out,
            readme_tpl,
            "README.md",
            false,
            "README (build, run, next steps)",
        )?;
    }
    Ok(out)
}

/// Post-render fix-ups (spec 3.8.1 step 5b): Unix line endings, exactly
/// one trailing newline.
fn normalize(text: &str) -> String {
    let mut s = text.replace("\r\n", "\n").replace('\r', "\n");
    while s.ends_with("\n\n") {
        s.pop();
    }
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// Writes rendered files under `root`, creating subdirectories.
///
/// On any failure the partial project is removed, so a failed scaffold
/// never leaves a half-written tree (spec 3.8.1 step 4). Returns the
/// paths written, relative to `root`.
pub fn write_all(root: &Path, files: &[OutputFile]) -> Result<Vec<PathBuf>> {
    let result = write_inner(root, files);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(root);
    }
    result
}

fn write_inner(root: &Path, files: &[OutputFile]) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for file in files {
        let dest = root.join(&file.rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create directory {}", parent.display()))?;
        }
        std::fs::write(&dest, &file.text)
            .with_context(|| format!("could not write {}", dest.display()))?;
        if file.executable {
            set_executable(&dest);
        }
        written.push(file.rel.clone());
    }
    Ok(written)
}

/// Sets the owner executable bit on Unix; a no-op elsewhere (Windows
/// has no executable bit and scripts run via `sh` anyway).
#[cfg(unix)]
fn set_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut mode = meta.permissions().mode();
        mode |= 0o111;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scaffold::{Detection, ScaffoldOptions};

    fn app_ctx(name: &str) -> ScaffoldContext {
        let opts = ScaffoldOptions::new(TemplateKind::App, name);
        ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap()
    }

    #[test]
    fn app_defaults_render_every_file() {
        let ctx = app_ctx("demoapp");
        let files = render_all(&ctx, true).unwrap();
        let rels: Vec<String> = files
            .iter()
            .map(|f| f.rel.to_string_lossy().replace('\\', "/"))
            .collect();
        for want in [
            "src/main.c",
            "CMakeLists.txt",
            "cmake/toolchain-qnx.cmake",
            ".foundry-scaffold.txt",
            ".gitignore",
            "scripts/qemu-boot.sh",
            "scripts/qemu-stop.sh",
            "README.md",
        ] {
            assert!(rels.iter().any(|r| r == want), "missing {want} in {rels:?}");
        }
        let main = files.iter().find(|f| f.rel.ends_with("main.c")).unwrap();
        assert!(main.text.contains("demoapp"), "name substituted");
        assert!(main.text.contains("slog2_register"), "slogger2 present");
        assert!(!main.text.contains("{{"), "no raw tera left: {}", main.text);
    }

    #[test]
    fn without_slogger2_removes_registration() {
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demoapp");
        opts.with_slogger2 = false;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = files.iter().find(|f| f.rel.ends_with("main.c")).unwrap();
        assert!(!main.text.contains("slog2_register"), "no register call");
        assert!(main.text.contains("LOG_INFO"), "macros still present");
    }

    #[test]
    fn signals_and_args_add_their_blocks() {
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demoapp");
        opts.with_signals = true;
        opts.with_args = true;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = files.iter().find(|f| f.rel.ends_with("main.c")).unwrap();
        assert!(main.text.contains("sigaction"), "signal block present");
        assert!(main.text.contains("getopt"), "args block present");
        assert!(main.text.contains("Usage:"), "usage text present");
    }

    #[test]
    fn make_build_system_skips_cmake_files() {
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demoapp");
        opts.build_system = Some(BuildSystem::Make);
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, false).unwrap();
        assert!(files.iter().any(|f| f.rel.ends_with("Makefile")));
        assert!(!files.iter().any(|f| f.rel.ends_with("CMakeLists.txt")));
        assert!(!files.iter().any(|f| f.rel.ends_with("README.md")));
    }

    #[test]
    fn write_all_creates_tree_and_scripts_are_executable() {
        let ctx = app_ctx("demoapp");
        let files = render_all(&ctx, true).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demoapp");
        let written = write_all(&root, &files).unwrap();
        assert_eq!(written.len(), files.len());
        assert!(root.join("src/main.c").is_file());
        assert!(root.join("CMakeLists.txt").is_file());
        assert!(root.join("scripts/qemu-boot.sh").is_file());
        let text = std::fs::read_to_string(root.join("src/main.c")).unwrap();
        assert!(text.ends_with('\n') && !text.contains('\r'), "unix eol");
    }

    #[test]
    fn port_defaults_render_every_file() {
        let opts = ScaffoldOptions::new(TemplateKind::Port, "porttest");
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let rels = rels_of(&files);
        for want in [
            "PORTING.md",
            "cmake/toolchain-qnx.cmake",
            "CMakeLists.txt",
            "scripts/qemu-build-and-test.sh",
            ".foundry-scaffold.txt",
            ".gitignore",
            "scripts/qemu-boot.sh",
            "scripts/qemu-stop.sh",
            "README.md",
        ] {
            assert!(rels.iter().any(|r| r == want), "missing {want} in {rels:?}");
        }
        assert!(!rels.iter().any(|r| r.contains("configure-qnx")
            || r.contains("cross-qnx")
            || r.contains("qnx-vars")));
        let porting = file_text(&files, "PORTING.md");
        assert!(porting.text.contains("porttest"), "name in workbook");
        assert!(
            porting.text.contains("Upstream build system not recorded"),
            "unknown upstream section"
        );
        assert!(!porting.text.contains("{{"), "no raw tera in PORTING.md");
        let toolchain = file_text(&files, "cmake/toolchain-qnx.cmake");
        assert!(
            toolchain.text.contains("CMAKE_SYSTEM_NAME QNX"),
            "toolchain names QNX"
        );
        assert!(!toolchain.text.contains("{{"), "no raw tera in toolchain");
        let qemu = file_text(&files, "scripts/qemu-build-and-test.sh");
        assert!(qemu.executable, "qemu script executable");
        assert!(!qemu.text.contains("{{"), "no raw tera in qemu script");
        let meta = file_text(&files, ".foundry-scaffold.txt");
        assert!(meta.text.contains("template=port"), "meta names port");
    }

    #[test]
    fn port_upstream_files_match_upstream_system() {
        for (system, want, not_want) in [
            ("cmake", "CMakeLists.txt", "configure-qnx.sh"),
            ("autotools", "scripts/configure-qnx.sh", "CMakeLists.txt"),
            ("meson", "meson/cross-qnx.ini", "CMakeLists.txt"),
            ("make", "make/qnx-vars.mk", "CMakeLists.txt"),
        ] {
            let mut opts = ScaffoldOptions::new(TemplateKind::Port, "porttest");
            opts.upstream_build_system = Some(system.to_string());
            opts.source_url = Some("https://example.com/up.git".to_string());
            let ctx = ScaffoldContext::build(
                &opts,
                &crate::config::Config::default(),
                &Detection::default(),
                "2026-12-15",
            )
            .unwrap();
            let files = render_all(&ctx, true).unwrap();
            let rels = rels_of(&files);
            assert!(
                rels.iter().any(|r| r == want),
                "{system}: missing {want} in {rels:?}"
            );
            assert!(
                !rels.iter().any(|r| r.contains(not_want)),
                "{system}: unexpected {not_want} in {rels:?}"
            );
            let porting = file_text(&files, "PORTING.md");
            assert!(
                porting.text.contains("https://example.com/up.git"),
                "{system}: source url in workbook"
            );
            assert!(
                porting.text.contains(system),
                "{system}: system named in workbook"
            );
            for f in &files {
                assert!(
                    !f.text.contains("{{"),
                    "raw tera in {} ({system})",
                    f.rel.display()
                );
            }
        }
    }

    #[test]
    fn port_make_upstream_gets_wrapper_makefile() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Port, "porttest");
        opts.upstream_build_system = Some("make".to_string());
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.build_system, BuildSystem::Make);
        let files = render_all(&ctx, true).unwrap();
        let rels = rels_of(&files);
        assert!(rels.iter().any(|r| r == "Makefile"), "{rels:?}");
        assert!(rels.iter().any(|r| r == "make/qnx-vars.mk"), "{rels:?}");
        let makefile = file_text(&files, "Makefile");
        assert!(makefile.text.contains("upstream"), "wrapper delegates");
    }

    #[test]
    fn normalize_fixes_line_endings_and_trailing_newline() {
        assert_eq!(normalize("a\r\nb"), "a\nb\n");
        assert_eq!(normalize("a\n\n\n"), "a\n");
        assert_eq!(normalize("a\n"), "a\n");
    }

    fn resmgr_ctx(name: &str) -> ScaffoldContext {
        let opts = ScaffoldOptions::new(TemplateKind::Resmgr, name);
        ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap()
    }

    #[test]
    fn resmgr_defaults_render_every_file() {
        let ctx = resmgr_ctx("mydriver");
        let files = render_all(&ctx, true).unwrap();
        let rels: Vec<String> = files
            .iter()
            .map(|f| f.rel.to_string_lossy().replace('\\', "/"))
            .collect();
        for want in [
            "src/main.c",
            "CMakeLists.txt",
            "cmake/toolchain-qnx.cmake",
            ".foundry-scaffold.txt",
            ".gitignore",
            "scripts/qemu-boot.sh",
            "scripts/qemu-stop.sh",
            "README.md",
        ] {
            assert!(rels.iter().any(|r| r == want), "missing {want} in {rels:?}");
        }
        assert!(
            !rels.iter().any(|r| r.contains("_attr")),
            "no attr files by default: {rels:?}"
        );
        let main = files.iter().find(|f| f.rel.ends_with("main.c")).unwrap();
        assert!(
            main.text.contains("/dev/mydriver"),
            "device path substituted"
        );
        assert!(main.text.contains("resmgr_attach"), "attach present");
        assert!(
            main.text.contains("dispatch_context_alloc(dpp)"),
            "context alloc present"
        );
        let attach_pos = main.text.find("resmgr_attach(dpp").unwrap();
        let alloc_pos = main.text.find("dispatch_context_alloc(dpp)").unwrap();
        assert!(
            attach_pos < alloc_pos,
            "attach must come before context alloc"
        );
        assert!(main.text.contains("ENOTSUP"), "devctl returns ENOTSUP");
        assert!(
            main.text.contains("_IO_SET_READ_NBYTES"),
            "read nbytes macro"
        );
        assert!(
            main.text.contains("_IO_SET_WRITE_NBYTES"),
            "write nbytes macro"
        );
        assert!(!main.text.contains("{{"), "no raw tera left");
        assert!(!main.text.contains("io_stat"), "no stat handler by default");
    }

    #[test]
    fn resmgr_with_attr_and_notify_add_units() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        opts.with_attr = true;
        opts.with_notify = true;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let rels: Vec<String> = files
            .iter()
            .map(|f| f.rel.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(
            rels.iter().any(|r| r == "src/mydriver_attr.h"),
            "attr header: {rels:?}"
        );
        assert!(
            rels.iter().any(|r| r == "src/mydriver_attr.c"),
            "attr source: {rels:?}"
        );
        let main = files.iter().find(|f| f.rel.ends_with("main.c")).unwrap();
        assert!(main.text.contains("io_stat"), "stat handler with attr");
        assert!(
            main.text.contains("io_notify"),
            "notify handler with notify"
        );
        assert!(main.text.contains("iofunc_notify"), "notify call present");
        let cmake = files
            .iter()
            .find(|f| f.rel.ends_with("CMakeLists.txt"))
            .unwrap();
        assert!(
            cmake.text.contains("mydriver_attr.c"),
            "cmake lists attr source"
        );
    }

    fn service_ctx(name: &str) -> ScaffoldContext {
        let opts = ScaffoldOptions::new(TemplateKind::Service, name);
        ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap()
    }

    fn rels_of(files: &[OutputFile]) -> Vec<String> {
        files
            .iter()
            .map(|f| f.rel.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    fn file_text<'a>(files: &'a [OutputFile], rel: &str) -> &'a OutputFile {
        files
            .iter()
            .find(|f| f.rel.to_string_lossy().replace('\\', "/") == rel)
            .unwrap_or_else(|| panic!("missing {rel}"))
    }

    #[test]
    fn service_defaults_render_every_file() {
        let ctx = service_ctx("demosvc");
        let files = render_all(&ctx, true).unwrap();
        let rels = rels_of(&files);
        for want in [
            "src/main.c",
            "client/main.c",
            "buildfile-snippet.txt",
            "CMakeLists.txt",
            "cmake/toolchain-qnx.cmake",
            ".foundry-scaffold.txt",
            ".gitignore",
            "scripts/qemu-boot.sh",
            "scripts/qemu-stop.sh",
            "README.md",
        ] {
            assert!(rels.iter().any(|r| r == want), "missing {want} in {rels:?}");
        }
        let main = file_text(&files, "src/main.c");
        assert!(main.text.contains("name_attach"), "attach present");
        assert!(main.text.contains("MsgReceive"), "receive present");
        assert!(
            main.text.find("name_attach(NULL").unwrap()
                < main.text.find("MsgReceive(chid").unwrap(),
            "attach must come before receive"
        );
        assert!(main.text.contains("ENOSYS"), "unknown type replies ENOSYS");
        assert!(main.text.contains("demosvc"), "channel name substituted");
        assert!(!main.text.contains("{{"), "no raw tera left in main");
        assert!(!main.text.contains("timer_create"), "no timer by default");
        let client = file_text(&files, "client/main.c");
        assert!(client.text.contains("name_open"), "client opens by name");
        assert!(client.text.contains("MsgSend"), "client sends messages");
        assert!(client.text.contains("name_close"), "client closes");
        assert!(!client.text.contains("{{"), "no raw tera left in client");
        let cmake = file_text(&files, "CMakeLists.txt");
        assert!(cmake.text.contains("demosvc_client"), "cmake builds client");
        let snippet = file_text(&files, "buildfile-snippet.txt");
        assert!(snippet.text.contains("demosvc"), "snippet names service");
        assert!(!snippet.text.contains("{{"), "no raw tera left in snippet");
    }

    #[test]
    fn service_with_timer_adds_timer_block() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Service, "demosvc");
        opts.with_timer = true;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = file_text(&files, "src/main.c");
        assert!(main.text.contains("timer_create"), "timer setup present");
        assert!(main.text.contains("timer_settime"), "timer arm present");
        assert!(
            main.text.contains("_PULSE_TIMER"),
            "timer pulse code present"
        );
        assert!(!main.text.contains("{{"), "no raw tera left");
    }

    #[test]
    fn service_without_pulse_removes_pulse_handlers() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Service, "demosvc");
        opts.with_pulse = false;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = file_text(&files, "src/main.c");
        assert!(!main.text.contains("handle_user_pulse"), "user pulse gone");
        assert!(!main.text.contains("_PULSE_USER"), "user pulse code gone");
        assert!(main.text.contains("name_attach"), "messages still work");
        assert!(!main.text.contains("{{"), "no raw tera left");
    }

    #[test]
    fn service_timer_without_pulse_still_renders_timer() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Service, "demosvc");
        opts.with_pulse = false;
        opts.with_timer = true;
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = file_text(&files, "src/main.c");
        assert!(main.text.contains("_PULSE_TIMER"), "timer code kept");
        assert!(
            main.text.contains("handle_timer_pulse"),
            "timer handler kept"
        );
        assert!(!main.text.contains("{{"), "no raw tera left");
    }

    #[test]
    fn service_custom_channel_name_is_substituted() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Service, "demosvc");
        opts.channel_name = Some("custom-chan".to_string());
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let files = render_all(&ctx, true).unwrap();
        let main = file_text(&files, "src/main.c");
        assert!(main.text.contains("custom-chan"), "main uses channel name");
        let client = file_text(&files, "client/main.c");
        assert!(
            client.text.contains("custom-chan"),
            "client uses channel name"
        );
    }
}
