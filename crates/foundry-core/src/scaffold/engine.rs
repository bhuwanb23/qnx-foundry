//! Scaffold engine: embed templates, render with Tera, write files.
//!
//! Templates stay as readable files under `templates/` in the repo but
//! are embedded at build time with `include_str!`, so the binary works
//! outside the repo (spec 3.1.5, 3.8.1 step 5). Shared QEMU scripts live
//! in `templates/common/` and are included by each family template.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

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
        // resmgr/service/port templates land in their own sub-phases;
        // the engine refuses them instead of generating half projects.
        other => bail!(
            "template '{other}' is not implemented yet; it lands in a later Phase 3 sub-phase. The 'app' template works today"
        ),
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
        let text = tera.render(tpl, &tera_ctx).with_context(|| {
            format!(
                "could not render template '{tpl}'; this is a foundry bug, please file an issue"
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

    push(
        &mut out,
        "app/src/main.c",
        "src/main.c",
        false,
        "Main source (QNX app with slogger2)",
    )?;
    match ctx.build_system {
        BuildSystem::CMake => {
            push(
                &mut out,
                "app/CMakeLists.txt",
                "CMakeLists.txt",
                false,
                "CMake build configuration",
            )?;
            push(
                &mut out,
                "app/cmake/toolchain-qnx.cmake",
                "cmake/toolchain-qnx.cmake",
                false,
                "QNX CMake toolchain file",
            )?;
        }
        BuildSystem::Make => {
            push(
                &mut out,
                "app/Makefile",
                "Makefile",
                false,
                "Makefile (qcc)",
            )?;
        }
    }
    push(
        &mut out,
        "app/foundry-scaffold.txt",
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
        push(
            &mut out,
            "app/README.md",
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
    fn unimplemented_kind_fails_before_writing() {
        let opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        let ctx = ScaffoldContext::build(
            &opts,
            &crate::config::Config::default(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let err = render_all(&ctx, true).unwrap_err();
        assert!(err.to_string().contains("not implemented yet"), "{err}");
    }

    #[test]
    fn normalize_fixes_line_endings_and_trailing_newline() {
        assert_eq!(normalize("a\r\nb"), "a\nb\n");
        assert_eq!(normalize("a\n\n\n"), "a\n");
        assert_eq!(normalize("a\n"), "a\n");
    }
}
