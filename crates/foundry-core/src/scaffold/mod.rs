//! Phase 3.1 foundation for `foundry scaffold` (spec 3.1 to 3.3).
//!
//! This module holds the pure logic: template kinds, project-name
//! validation, name transforms, and the template context. File
//! rendering lives in [`engine`]; the CLI lives in `foundry-cli`.
//! Nothing here runs an outside process, so every fn is testable offline.

pub mod engine;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{bail, Result};

/// One of the four template families (spec 3.1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateKind {
    /// Standalone application. Low complexity.
    App,
    /// Resource manager. High complexity.
    Resmgr,
    /// Background service. Medium complexity.
    Service,
    /// Linux-to-QNX porting scaffold. Medium complexity.
    Port,
}

impl TemplateKind {
    /// Short name used on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            TemplateKind::App => "app",
            TemplateKind::Resmgr => "resmgr",
            TemplateKind::Service => "service",
            TemplateKind::Port => "port",
        }
    }

    /// One-line description for menus and help text (spec 3.10.2).
    pub fn description(self) -> &'static str {
        match self {
            TemplateKind::App => "Standalone application (start here if you are new to QNX)",
            TemplateKind::Resmgr => "Resource manager (device driver / virtual filesystem)",
            TemplateKind::Service => "Background service with IPC message passing",
            TemplateKind::Port => "Scaffold for porting a Linux project to QNX",
        }
    }

    /// All four kinds, in menu order.
    pub fn all() -> [TemplateKind; 4] {
        [
            TemplateKind::App,
            TemplateKind::Resmgr,
            TemplateKind::Service,
            TemplateKind::Port,
        ]
    }
}

impl fmt::Display for TemplateKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Valid templates with descriptions, one per line (spec 3.8.1 step 1).
pub fn template_list() -> String {
    TemplateKind::all()
        .iter()
        .map(|k| format!("{} - {}", k.as_str(), k.description()))
        .collect::<Vec<_>>()
        .join("\n  ")
}

/// Lightweight environment problems for scaffold step 2 (spec 3.8.1).
///
/// Pure: the CLI probes the machine and passes three booleans. Returns
/// one human message per missing essential (SDP, qcc, QEMU).
pub fn environment_problems(sdp_present: bool, qcc_found: bool, qemu_found: bool) -> Vec<String> {
    let mut problems = Vec::new();
    if !sdp_present {
        problems
            .push("QNX SDP not found (no SDP version detected); run `foundry doctor`".to_string());
    }
    if !qcc_found {
        problems.push("qcc compiler not found on PATH; run `foundry doctor`".to_string());
    }
    if !qemu_found {
        problems.push("QEMU emulator not found; run `foundry doctor`".to_string());
    }
    problems
}

impl FromStr for TemplateKind {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "app" => Ok(TemplateKind::App),
            "resmgr" => Ok(TemplateKind::Resmgr),
            "service" => Ok(TemplateKind::Service),
            "port" => Ok(TemplateKind::Port),
            other => {
                let list = TemplateKind::all()
                    .iter()
                    .map(|k| format!("{} - {}", k.as_str(), k.description()))
                    .collect::<Vec<_>>()
                    .join("\n  ");
                bail!("unknown template '{other}'; valid templates:\n  {list}")
            }
        }
    }
}

/// Build system to generate (spec 3.2.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BuildSystem {
    /// CMake. The default for every template except `port`.
    #[default]
    CMake,
    /// Plain Makefile.
    Make,
}

impl BuildSystem {
    /// Short name used in the context and on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            BuildSystem::CMake => "cmake",
            BuildSystem::Make => "make",
        }
    }
}

impl fmt::Display for BuildSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BuildSystem {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "cmake" => Ok(BuildSystem::CMake),
            "make" => Ok(BuildSystem::Make),
            other => bail!("unknown build system '{other}'; use cmake or make"),
        }
    }
}

/// Target architecture for a scaffold (spec 3.2.2).
///
/// Unlike [`crate::config::Arch`], this can be `Both` because one
/// generated project can build for two targets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScaffoldArch {
    /// 64-bit x86 (the default).
    #[default]
    X86_64,
    /// 64-bit ARM, little-endian.
    Aarch64,
    /// Both targets.
    Both,
}

impl ScaffoldArch {
    /// Short name used in the template context.
    pub fn as_str(self) -> &'static str {
        match self {
            ScaffoldArch::X86_64 => "x86_64",
            ScaffoldArch::Aarch64 => "aarch64",
            ScaffoldArch::Both => "both",
        }
    }

    /// QEMU binary name for a single-arch build.
    ///
    /// For `Both` the caller picks per build; this returns the x86_64
    /// binary and the generated scripts switch on the target.
    pub fn qemu_binary(self) -> &'static str {
        match self {
            ScaffoldArch::Aarch64 => "qemu-system-aarch64",
            ScaffoldArch::X86_64 | ScaffoldArch::Both => "qemu-system-x86_64",
        }
    }

    /// QEMU machine flags for a single-arch build (spec 3.3.2).
    pub fn qemu_arch_flags(self) -> &'static str {
        match self {
            ScaffoldArch::X86_64 => "-machine pc",
            ScaffoldArch::Aarch64 => "-machine virt",
            ScaffoldArch::Both => "",
        }
    }
}

impl From<crate::config::Arch> for ScaffoldArch {
    fn from(arch: crate::config::Arch) -> Self {
        match arch {
            crate::config::Arch::X86_64 => ScaffoldArch::X86_64,
            crate::config::Arch::Aarch64 => ScaffoldArch::Aarch64,
        }
    }
}

impl fmt::Display for ScaffoldArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScaffoldArch {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "x86_64" | "x86-64" | "amd64" => Ok(ScaffoldArch::X86_64),
            "aarch64" | "arm64" => Ok(ScaffoldArch::Aarch64),
            "both" => Ok(ScaffoldArch::Both),
            other => bail!("unknown architecture '{other}'; use x86_64, aarch64, or both"),
        }
    }
}

/// Maximum project-name length in characters (spec 3.2.4).
pub const MAX_NAME_LEN: usize = 64;

/// Version of the built-in templates (spec 3.9.1).
///
/// Bump this when template output changes in a way a user would want
/// to know about. Every generated project records it (README and
/// `.foundry-scaffold.txt`). It is not the tool version: the tool can
/// change without the templates changing.
pub const TEMPLATE_VERSION: &str = "0.1.0";

/// Inputs for one scaffold run before detection fills the gaps.
///
/// Build with [`ScaffoldOptions::new`], tweak fields, then call
/// [`ScaffoldContext::build`] with config facts and detected values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldOptions {
    /// Template family.
    pub kind: TemplateKind,
    /// Project name as the user typed it.
    pub project_name: String,
    /// Author from `--author` (wins over config and detection).
    pub author: Option<String>,
    /// Target architecture; `None` means use the config arch.
    pub arch: Option<ScaffoldArch>,
    /// Parent directory for the new project. `None` means current dir.
    pub output: Option<PathBuf>,
    /// Do not run `git init` in the new project.
    pub no_git: bool,
    /// Skip the generated README.
    pub no_readme: bool,
    /// Build system; `None` means the template default.
    pub build_system: Option<BuildSystem>,
    /// `app`: include slogger2 setup. Default true (opt-out flag).
    pub with_slogger2: bool,
    /// `app`: include signal handling boilerplate.
    pub with_signals: bool,
    /// `app`: include argument parsing boilerplate.
    pub with_args: bool,
    /// `resmgr`: mount path. Default `/dev/<project-name>`.
    pub device_path: Option<String>,
    /// `resmgr`: include attribute store.
    pub with_attr: bool,
    /// `resmgr`: include ionotify support.
    pub with_notify: bool,
    /// `service`: nameserver channel name. Default project name.
    pub channel_name: Option<String>,
    /// `service`: include pulse handling. Default true.
    pub with_pulse: bool,
    /// `service`: include periodic timer boilerplate.
    pub with_timer: bool,
    /// `port`: upstream repository URL (documentation only).
    pub source_url: Option<String>,
    /// `port`: upstream build system, when known.
    pub upstream_build_system: Option<String>,
    /// Exact command as run, for the record and README. Empty means
    /// the context rebuilds one from the other fields (tests only).
    pub exact_command: Option<String>,
}

impl ScaffoldOptions {
    /// Options with spec defaults for `kind` and `project_name`.
    pub fn new(kind: TemplateKind, project_name: impl Into<String>) -> Self {
        Self {
            kind,
            project_name: project_name.into(),
            author: None,
            arch: None,
            output: None,
            no_git: false,
            no_readme: false,
            build_system: None,
            with_slogger2: true,
            with_signals: false,
            with_args: false,
            device_path: None,
            with_attr: false,
            with_notify: false,
            channel_name: None,
            with_pulse: true,
            with_timer: false,
            source_url: None,
            upstream_build_system: None,
            exact_command: None,
        }
    }

    /// Build system after the template default is applied.
    pub fn resolved_build_system(&self) -> BuildSystem {
        self.build_system.unwrap_or(match self.kind {
            TemplateKind::Port => match self
                .upstream_build_system
                .as_deref()
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref()
            {
                Some("make") => BuildSystem::Make,
                _ => BuildSystem::CMake,
            },
            _ => BuildSystem::CMake,
        })
    }
}

/// Facts detected outside the name/flag logic (spec 3.3.4 steps 2 and 4).
///
/// The CLI fills this from config, git, system user name, and the
/// shared SDP reader. Tests pass plain values; no real git, user, or
/// disk access happens inside [`ScaffoldContext::build`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detection {
    /// QNX SDP version string, for example `8.0.1`; `None` if unknown.
    pub qnx_sdp_version: Option<String>,
    /// `$QNX_HOST` when set.
    pub qnx_host: Option<PathBuf>,
    /// `$QNX_TARGET` when set.
    pub qnx_target: Option<PathBuf>,
    /// Fallback author from `git config user.name`.
    pub git_author_name: Option<String>,
    /// Fallback author from the system user name.
    pub system_user_name: Option<String>,
}

/// The full template context (spec 3.3.1 to 3.3.3), built once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldContext {
    /// Template family.
    pub kind: TemplateKind,
    /// Project name as provided by the user.
    pub project_name: String,
    /// Uppercase name for C macros, e.g. `MY_APP`.
    pub project_name_upper: String,
    /// Snake-case name, e.g. `my_app`.
    pub project_name_snake: String,
    /// CamelCase name, e.g. `MyApp`.
    pub project_name_camel: String,
    /// Binary name (hyphens become underscores).
    pub binary_name: String,
    /// Author name for headers and README.
    pub author_name: String,
    /// Current year, four digits.
    pub year: String,
    /// Current date, ISO-8601 `YYYY-MM-DD`.
    pub date: String,
    /// Detected SDP version, or `unknown` when detection found none.
    pub qnx_sdp_version: String,
    /// Target architecture: `x86_64`, `aarch64`, or `both`.
    pub target_arch: ScaffoldArch,
    /// `$QNX_TARGET` path, or the literal `$QNX_TARGET` when unset.
    pub qnx_target_path: String,
    /// `$QNX_HOST` path, or the literal `$QNX_HOST` when unset.
    pub qnx_host_path: String,
    /// True when host or target path fell back to the literal form.
    pub qnx_paths_missing: bool,
    /// Build system to generate.
    pub build_system: BuildSystem,
    /// Minimum CMake version to declare (3.21 for QNX support).
    pub cmake_minimum_version: String,
    /// C standard to use.
    pub c_standard: String,
    /// C++ standard to use.
    pub cpp_standard: String,
    /// QEMU binary for the target (x86_64 binary when `both`).
    pub qemu_binary: String,
    /// QEMU architecture flags (empty when `both`).
    pub qemu_arch_flags: String,
    /// SSH forwarding port (default 2222).
    pub qemu_ssh_port: u16,
    /// QEMU RAM in MB (default 2048).
    pub qemu_memory_mb: u32,
    /// Foundry version that generated the project.
    pub foundry_version: String,
    /// Template version that generated the project (spec 3.9.1).
    pub template_version: String,
    /// Exact scaffold command line, for documentation.
    pub foundry_scaffold_command: String,
    /// `app` only: include slogger2 setup.
    pub with_slogger2: bool,
    /// `app` only: include signal handling.
    pub with_signals: bool,
    /// `app` only: include argument parsing.
    pub with_args: bool,
    /// `resmgr` only: mount path (always populated).
    pub device_path: String,
    /// `resmgr` only: QNX resmgr flags at init.
    pub resmgr_flags: String,
    /// `resmgr` only: include attribute store.
    pub with_attr: bool,
    /// `resmgr` only: include ionotify support.
    pub with_notify: bool,
    /// `resmgr` only: I/O handlers to generate.
    pub io_funcs: Vec<String>,
    /// `service` only: nameserver channel name.
    pub channel_name: String,
    /// `service` only: include pulse handling.
    pub with_pulse: bool,
    /// `service` only: include periodic timer.
    pub with_timer: bool,
    /// `service` only: pulse code definitions.
    pub pulse_codes: Vec<String>,
    /// `port` only: upstream repository URL, if given.
    pub source_url: String,
    /// `port` only: upstream build system, if known.
    pub upstream_build_system: String,
    /// `port` only: instructional porting-notes placeholder.
    pub porting_notes_placeholder: String,
}

impl ScaffoldContext {
    /// Builds the context in spec order (3.3.4): options win, then
    /// config, with detection filling SDP paths, version, author.
    ///
    /// `cfg` supplies arch/qnx/qemu defaults. `today` is the ISO date
    /// and `foundry_version` the generator version, injected so tests
    /// stay fixed. The scaffold command line is rebuilt from inputs.
    pub fn build(
        opts: &ScaffoldOptions,
        cfg: &crate::config::Config,
        det: &Detection,
        today: &str,
    ) -> Result<Self> {
        validate_project_name(&opts.project_name)?;
        let name = &opts.project_name;
        let arch = opts.arch.unwrap_or_else(|| cfg.qnx.arch.into());
        let author = opts
            .author
            .clone()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| cfg.git.author_name.clone())
            .or_else(|| det.git_author_name.clone())
            .or_else(|| det.system_user_name.clone())
            .unwrap_or_else(|| "QNX Developer".to_string());
        let qemu_binary = match arch {
            ScaffoldArch::Aarch64 => cfg.qemu.binary_for(crate::config::Arch::Aarch64),
            _ => cfg.qemu.binary_for(crate::config::Arch::X86_64),
        }
        .to_string_lossy()
        .into_owned();
        let (host_path, target_path, missing) = qnx_paths(cfg, det);
        // Spec 3.3.4 step 6: catch bad inputs before any file write.
        let device_path = opts
            .device_path
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| format!("/dev/{name}"));
        let channel_name = opts
            .channel_name
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| name.clone());
        validate_context(opts, &device_path, &channel_name)?;
        let io_funcs = {
            let mut fns = vec!["open", "close", "read", "write"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>();
            if opts.with_attr {
                fns.push("stat".to_string());
            }
            fns.push("devctl".to_string());
            fns
        };
        let pulse_codes = if opts.with_pulse {
            vec!["PULSE_TIMER".to_string(), "PULSE_USER".to_string()]
        } else {
            Vec::new()
        };
        Ok(Self {
            kind: opts.kind,
            project_name: name.clone(),
            project_name_upper: to_upper(name),
            project_name_snake: to_snake(name),
            project_name_camel: to_camel(name),
            binary_name: to_binary_name(name),
            author_name: author,
            year: today.get(..4).unwrap_or(today).to_string(),
            date: today.to_string(),
            qnx_sdp_version: det
                .qnx_sdp_version
                .clone()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| "unknown".to_string()),
            target_arch: arch,
            qnx_target_path: target_path,
            qnx_host_path: host_path,
            qnx_paths_missing: missing,
            build_system: opts.resolved_build_system(),
            cmake_minimum_version: "3.21".to_string(),
            c_standard: "C11".to_string(),
            cpp_standard: "C++17".to_string(),
            qemu_binary,
            qemu_arch_flags: arch.qemu_arch_flags().to_string(),
            qemu_ssh_port: cfg.qemu.ssh_port,
            qemu_memory_mb: cfg.qemu.memory_mb,
            foundry_version: env!("CARGO_PKG_VERSION").to_string(),
            template_version: TEMPLATE_VERSION.to_string(),
            foundry_scaffold_command: opts
                .exact_command
                .clone()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| scaffold_command(opts, arch)),
            with_slogger2: opts.with_slogger2,
            with_signals: opts.with_signals,
            with_args: opts.with_args,
            device_path,
            resmgr_flags: "_RESMGR_FLAG_ATTACH_DEFAULT".to_string(),
            with_attr: opts.with_attr,
            with_notify: opts.with_notify,
            io_funcs,
            channel_name,
            with_pulse: opts.with_pulse,
            with_timer: opts.with_timer,
            pulse_codes,
            source_url: opts.source_url.clone().unwrap_or_default(),
            upstream_build_system: opts
                .upstream_build_system
                .clone()
                .map(|v| v.trim().to_ascii_lowercase())
                .unwrap_or_default(),
            porting_notes_placeholder: "TODO: record porting decisions for this section."
                .to_string(),
        })
    }

    /// Renders this context for the Tera engine (spec 3.3.2).
    pub fn to_tera_context(&self) -> tera::Context {
        let mut ctx = tera::Context::new();
        ctx.insert("template_kind", self.kind.as_str());
        ctx.insert("project_name", &self.project_name);
        ctx.insert("project_name_upper", &self.project_name_upper);
        ctx.insert("project_name_snake", &self.project_name_snake);
        ctx.insert("project_name_camel", &self.project_name_camel);
        ctx.insert("binary_name", &self.binary_name);
        ctx.insert("author_name", &self.author_name);
        ctx.insert("year", &self.year);
        ctx.insert("date", &self.date);
        ctx.insert("qnx_sdp_version", &self.qnx_sdp_version);
        ctx.insert("target_arch", self.target_arch.as_str());
        ctx.insert("qnx_target_path", &self.qnx_target_path);
        ctx.insert("qnx_host_path", &self.qnx_host_path);
        ctx.insert("qnx_paths_missing", &self.qnx_paths_missing);
        ctx.insert("build_system", self.build_system.as_str());
        ctx.insert("cmake_minimum_version", &self.cmake_minimum_version);
        ctx.insert("c_standard", &self.c_standard);
        ctx.insert("cpp_standard", &self.cpp_standard);
        ctx.insert("qemu_binary", &self.qemu_binary);
        ctx.insert("qemu_arch_flags", &self.qemu_arch_flags);
        ctx.insert("qemu_ssh_port", &self.qemu_ssh_port);
        ctx.insert("qemu_memory_mb", &self.qemu_memory_mb);
        ctx.insert("foundry_version", &self.foundry_version);
        ctx.insert("template_version", &self.template_version);
        ctx.insert("foundry_scaffold_command", &self.foundry_scaffold_command);
        ctx.insert("with_slogger2", &self.with_slogger2);
        ctx.insert("with_signals", &self.with_signals);
        ctx.insert("with_args", &self.with_args);
        ctx.insert("device_path", &self.device_path);
        ctx.insert("resmgr_flags", &self.resmgr_flags);
        ctx.insert("with_attr", &self.with_attr);
        ctx.insert("with_notify", &self.with_notify);
        ctx.insert("io_funcs", &self.io_funcs);
        ctx.insert("channel_name", &self.channel_name);
        ctx.insert("with_pulse", &self.with_pulse);
        ctx.insert("with_timer", &self.with_timer);
        ctx.insert("pulse_codes", &self.pulse_codes);
        ctx.insert("source_url", &self.source_url);
        ctx.insert("upstream_build_system", &self.upstream_build_system);
        ctx.insert("porting_notes_placeholder", &self.porting_notes_placeholder);
        ctx
    }
}

fn qnx_paths(cfg: &crate::config::Config, det: &Detection) -> (String, String, bool) {
    let host = det
        .qnx_host
        .clone()
        .or_else(|| cfg.qnx.host_dir.clone())
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|v| !v.trim().is_empty());
    let target = det
        .qnx_target
        .clone()
        .or_else(|| cfg.qnx.target_dir.clone())
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|v| !v.trim().is_empty());
    let missing = host.is_none() || target.is_none();
    (
        host.unwrap_or_else(|| "$QNX_HOST".to_string()),
        target.unwrap_or_else(|| "$QNX_TARGET".to_string()),
        missing,
    )
}

/// Checks fields that have no safe default (spec 3.3.4 steps 6-7).
fn validate_context(opts: &ScaffoldOptions, device_path: &str, channel_name: &str) -> Result<()> {
    match opts.kind {
        TemplateKind::Resmgr => {
            if !device_path.starts_with("/dev/") {
                bail!(
                    "invalid device path '{device_path}': a resmgr mounts under /dev/ (for example /dev/{})",
                    opts.project_name
                );
            }
        }
        TemplateKind::Service => {
            if !channel_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                bail!(
                    "invalid channel name '{channel_name}': use only letters, digits, underscores, and hyphens"
                );
            }
        }
        TemplateKind::Port => {
            if let Some(system) = opts.upstream_build_system.as_deref() {
                match system.trim().to_ascii_lowercase().as_str() {
                    "cmake" | "autotools" | "meson" | "make" => {}
                    other => bail!(
                        "unknown upstream build system '{other}'; use cmake, autotools, meson, or make"
                    ),
                }
            }
        }
        TemplateKind::App => {}
    }
    Ok(())
}

fn scaffold_command(opts: &ScaffoldOptions, arch: ScaffoldArch) -> String {
    let mut cmd = format!("foundry scaffold {} {}", opts.kind, opts.project_name);
    cmd.push_str(&format!(" --arch {arch}"));
    cmd.push_str(&format!(" --build-system {}", opts.resolved_build_system()));
    if let Some(out) = &opts.output {
        cmd.push_str(&format!(" --output {}", out.display()));
    }
    if let Some(author) = &opts.author {
        cmd.push_str(&format!(" --author {author}"));
    }
    if opts.no_git {
        cmd.push_str(" --no-git");
    }
    if opts.no_readme {
        cmd.push_str(" --no-readme");
    }
    if opts.kind == TemplateKind::Port {
        if let Some(url) = &opts.source_url {
            if !url.trim().is_empty() {
                cmd.push_str(&format!(" --source-url {url}"));
            }
        }
        if let Some(system) = &opts.upstream_build_system {
            let system = system.trim().to_ascii_lowercase();
            if !system.is_empty() {
                cmd.push_str(&format!(" --upstream-build-system {system}"));
            }
        }
    }
    cmd
}

const C_KEYWORDS: &[&str] = &[
    "auto",
    "break",
    "case",
    "char",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "typedef",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_bool",
    "_complex",
    "_imaginary",
];

/// QNX reserved names rejected as project names (spec 3.2.4).
const QNX_RESERVED: &[&str] = &["procnto", "procnto-smp", "io-sock", "io-pkt"];

/// Checks a project name against every rule in spec 3.2.4.
///
/// The error always names the broken rule and gives a suggested fix.
pub fn validate_project_name(name: &str) -> Result<()> {
    let suggestion = suggest_project_name(name);
    let fail = |rule: &str| -> anyhow::Error {
        anyhow::anyhow!("invalid project name '{name}': {rule}; try '{suggestion}' instead")
    };

    if name.is_empty() {
        return Err(fail("the name must not be empty"));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(fail(&format!(
            "the name is {n} characters; the maximum is {MAX_NAME_LEN}",
            n = name.chars().count()
        )));
    }
    let first = name.chars().next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(fail(
            "the name must start with a letter or underscore, not a digit or symbol",
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '_' || *c == '-'))
    {
        return Err(fail(&format!(
            "the character '{bad}' is not allowed; use only letters, digits, underscores, and hyphens"
        )));
    }
    if !name.chars().any(|c| c.is_ascii_alphabetic()) {
        return Err(fail("the name must contain at least one letter"));
    }
    let lower = name.to_ascii_lowercase();
    if C_KEYWORDS.contains(&lower.as_str()) {
        return Err(fail(&format!("'{name}' is a C keyword")));
    }
    if QNX_RESERVED.contains(&lower.as_str()) {
        return Err(fail(&format!(
            "'{name}' is a reserved QNX name (a QNX system process)"
        )));
    }
    Ok(())
}

/// Builds a corrected name from any input (spec 3.2.4).
///
/// Keeps letters, digits, underscores, and hyphens; turns other
/// characters into underscores; prefixes an underscore when the name
/// would start with a digit; truncates to [`MAX_NAME_LEN`]; appends
/// `_app` when the result is empty or reserved.
pub fn suggest_project_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out = out.chars().take(MAX_NAME_LEN).collect();
    let lower = out.to_ascii_lowercase();
    if out.is_empty()
        || !out.chars().any(|c| c.is_ascii_alphabetic())
        || C_KEYWORDS.contains(&lower.as_str())
        || QNX_RESERVED.contains(&lower.as_str())
    {
        out = format!("{out}_app");
        out = out.chars().take(MAX_NAME_LEN).collect();
    }
    if out.is_empty() {
        out = "my_app".to_string();
    }
    out
}

/// `project_name_upper`: hyphens and spaces become underscores, then
/// uppercase. Example: `my-cool-app` gives `MY_COOL_APP` (spec 3.3.5).
pub fn to_upper(name: &str) -> String {
    name.chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect::<String>()
        .to_ascii_uppercase()
}

/// `project_name_snake`: split camel case, hyphens and spaces become
/// underscores, then lowercase. Example: `MyCoolApp` gives
/// `my_cool_app` (spec 3.3.5).
pub fn to_snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '-' || c == ' ' {
            push_underscore(&mut out);
            continue;
        }
        if c.is_ascii_uppercase() && i > 0 {
            let prev = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            if prev.is_ascii_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_ascii_uppercase() && next_is_lower)
            {
                push_underscore(&mut out);
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out.trim_matches('_').to_string()
}

fn push_underscore(out: &mut String) {
    if !out.is_empty() && !out.ends_with('_') {
        out.push('_');
    }
}

/// `project_name_camel`: split on hyphens, underscores, and spaces,
/// capitalize each word, join. Example: `my-cool-app` gives
/// `MyCoolApp` (spec 3.3.5).
pub fn to_camel(name: &str) -> String {
    let mut out = String::new();
    for word in name.split(['-', '_', ' ']) {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// `binary_name`: hyphens become underscores (spec 3.3.5).
pub fn to_binary_name(name: &str) -> String {
    name.replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_kinds_parse_and_describe() {
        assert_eq!("app".parse::<TemplateKind>().unwrap(), TemplateKind::App);
        assert_eq!(
            "RESMGR".parse::<TemplateKind>().unwrap(),
            TemplateKind::Resmgr
        );
        assert_eq!(
            "service".parse::<TemplateKind>().unwrap(),
            TemplateKind::Service
        );
        assert_eq!("port".parse::<TemplateKind>().unwrap(), TemplateKind::Port);
        assert_eq!(TemplateKind::all().len(), 4);
        let err = "widget".parse::<TemplateKind>().unwrap_err();
        assert!(err.to_string().contains("unknown template"), "{err}");
        assert!(err.to_string().contains("Standalone application"), "{err}");
        assert!(TemplateKind::App.description().contains("Standalone"));
    }

    #[test]
    fn environment_problems_reports_each_missing_essential() {
        assert!(environment_problems(true, true, true).is_empty());
        let all = environment_problems(false, false, false);
        assert_eq!(all.len(), 3);
        assert!(all[0].contains("SDP"));
        assert!(all[1].contains("qcc"));
        assert!(all[2].contains("QEMU"));
        let one = environment_problems(true, false, true);
        assert_eq!(one.len(), 1);
        assert!(one[0].contains("qcc"));
        assert!(template_list().contains("resmgr -"));
    }

    #[test]
    fn build_system_and_arch_parse() {
        assert_eq!("cmake".parse::<BuildSystem>().unwrap(), BuildSystem::CMake);
        assert_eq!("make".parse::<BuildSystem>().unwrap(), BuildSystem::Make);
        assert_eq!(BuildSystem::default(), BuildSystem::CMake);
        assert_eq!("both".parse::<ScaffoldArch>().unwrap(), ScaffoldArch::Both);
        assert_eq!(
            "arm64".parse::<ScaffoldArch>().unwrap(),
            ScaffoldArch::Aarch64
        );
        assert_eq!(
            ScaffoldArch::from(crate::config::Arch::Aarch64),
            ScaffoldArch::Aarch64
        );
        assert_eq!(ScaffoldArch::Aarch64.qemu_binary(), "qemu-system-aarch64");
    }

    #[test]
    fn valid_names_pass() {
        for name in ["myapp", "my-app", "my_app", "MyApp", "_app2", "a"] {
            assert!(validate_project_name(name).is_ok(), "{name} must pass");
        }
        assert!(validate_project_name(&"a".repeat(MAX_NAME_LEN)).is_ok());
    }

    #[test]
    fn empty_and_digit_start_fail_with_suggestion() {
        let err = validate_project_name("").unwrap_err();
        assert!(err.to_string().contains("must not be empty"), "{err}");
        let err = validate_project_name("2app").unwrap_err();
        assert!(err.to_string().contains("start with a letter"), "{err}");
        assert!(err.to_string().contains("_2app"), "{err}");
    }

    #[test]
    fn bad_characters_and_too_long_fail() {
        let err = validate_project_name("my app!").unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");
        let long = "a".repeat(MAX_NAME_LEN + 1);
        let err = validate_project_name(&long).unwrap_err();
        assert!(err.to_string().contains("maximum is 64"), "{err}");
    }

    #[test]
    fn keywords_and_qnx_names_fail_case_insensitively() {
        for name in ["int", "Static", "return", "procnto", "io-sock", "PROCNTO"] {
            assert!(validate_project_name(name).is_err(), "{name} must fail");
        }
        let err = validate_project_name("procnto").unwrap_err();
        assert!(err.to_string().contains("reserved QNX"), "{err}");
    }

    #[test]
    fn suggestions_fix_common_mistakes() {
        assert_eq!(suggest_project_name("my app!"), "my_app_");
        assert_eq!(suggest_project_name("2app"), "_2app");
        assert_eq!(suggest_project_name(""), "_app");
        assert_eq!(suggest_project_name("int"), "int_app");
        assert_eq!(suggest_project_name("procnto"), "procnto_app");
        assert_eq!(suggest_project_name("fine-name_1"), "fine-name_1");
        assert_eq!(
            suggest_project_name(&"a".repeat(100)).chars().count(),
            MAX_NAME_LEN
        );
    }

    #[test]
    fn upper_transform_matches_spec() {
        assert_eq!(to_upper("my-cool-app"), "MY_COOL_APP");
        assert_eq!(to_upper("my cool app"), "MY_COOL_APP");
        assert_eq!(to_upper("already_snake"), "ALREADY_SNAKE");
    }

    #[test]
    fn snake_transform_handles_camel_and_separators() {
        assert_eq!(to_snake("MyCoolApp"), "my_cool_app");
        assert_eq!(to_snake("my-cool-app"), "my_cool_app");
        assert_eq!(to_snake("my cool app"), "my_cool_app");
        assert_eq!(to_snake("my_cool_app"), "my_cool_app");
        assert_eq!(to_snake("HTTPServer"), "http_server");
        assert_eq!(to_snake("app2Go"), "app2_go");
    }

    #[test]
    fn camel_transform_matches_spec() {
        assert_eq!(to_camel("my-cool-app"), "MyCoolApp");
        assert_eq!(to_camel("my_cool_app"), "MyCoolApp");
        assert_eq!(to_camel("my cool app"), "MyCoolApp");
        assert_eq!(to_camel("app"), "App");
    }

    #[test]
    fn binary_name_replaces_only_hyphens() {
        assert_eq!(to_binary_name("my-cool-app"), "my_cool_app");
        assert_eq!(to_binary_name("my_app"), "my_app");
    }

    fn default_config() -> crate::config::Config {
        crate::config::Config::default()
    }

    #[test]
    fn context_builds_derived_names_and_defaults() {
        let opts = ScaffoldOptions::new(TemplateKind::App, "my-cool-app");
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.project_name_upper, "MY_COOL_APP");
        assert_eq!(ctx.project_name_snake, "my_cool_app");
        assert_eq!(ctx.project_name_camel, "MyCoolApp");
        assert_eq!(ctx.binary_name, "my_cool_app");
        assert_eq!(ctx.year, "2026");
        assert_eq!(ctx.date, "2026-12-15");
        assert_eq!(ctx.target_arch, ScaffoldArch::X86_64);
        assert_eq!(ctx.build_system, BuildSystem::CMake);
        assert_eq!(ctx.cmake_minimum_version, "3.21");
        assert_eq!(ctx.c_standard, "C11");
        assert_eq!(ctx.template_version, TEMPLATE_VERSION);
        assert_eq!(ctx.qemu_ssh_port, 2222);
        assert_eq!(ctx.qemu_memory_mb, 2048);
        assert!(ctx.with_slogger2);
        assert!(ctx
            .foundry_scaffold_command
            .starts_with("foundry scaffold app my-cool-app"));
    }

    #[test]
    fn missing_qnx_paths_use_literal_fallback_with_flag() {
        let opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.qnx_host_path, "$QNX_HOST");
        assert_eq!(ctx.qnx_target_path, "$QNX_TARGET");
        assert!(ctx.qnx_paths_missing);
        assert_eq!(ctx.qnx_sdp_version, "unknown");
    }

    #[test]
    fn author_fallback_chain_flag_config_git_system() {
        let det = Detection {
            git_author_name: Some("Git User".to_string()),
            system_user_name: Some("sysuser".to_string()),
            ..Detection::default()
        };
        let mut cfg = default_config();
        cfg.git.author_name = Some("Config User".to_string());
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        opts.author = Some("Flag User".to_string());
        let ctx = ScaffoldContext::build(&opts, &cfg, &det, "2026-12-15").unwrap();
        assert_eq!(ctx.author_name, "Flag User");
        let opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        let ctx = ScaffoldContext::build(&opts, &default_config(), &det, "2026-12-15").unwrap();
        assert_eq!(ctx.author_name, "Git User");
        let det = Detection {
            system_user_name: Some("sysuser".to_string()),
            ..Detection::default()
        };
        let ctx = ScaffoldContext::build(&opts, &default_config(), &det, "2026-12-15").unwrap();
        assert_eq!(ctx.author_name, "sysuser");
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.author_name, "QNX Developer");
    }

    #[test]
    fn arch_flag_overrides_config_and_both_keeps_x86_qemu() {
        let mut cfg = default_config();
        cfg.qnx.arch = crate::config::Arch::Aarch64;
        let opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        let ctx = ScaffoldContext::build(&opts, &cfg, &Detection::default(), "2026-12-15").unwrap();
        assert_eq!(ctx.target_arch, ScaffoldArch::Aarch64);
        assert_eq!(ctx.qemu_binary, "qemu-system-aarch64");
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        opts.arch = Some(ScaffoldArch::Both);
        let ctx = ScaffoldContext::build(&opts, &cfg, &Detection::default(), "2026-12-15").unwrap();
        assert_eq!(ctx.target_arch, ScaffoldArch::Both);
        assert_eq!(ctx.qemu_binary, "qemu-system-x86_64");
    }

    #[test]
    fn resmgr_defaults_device_path_and_io_funcs() {
        let opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.device_path, "/dev/mydriver");
        assert_eq!(
            ctx.io_funcs,
            vec!["open", "close", "read", "write", "devctl"]
        );
        let mut opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        opts.with_attr = true;
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert!(ctx.io_funcs.contains(&"stat".to_string()));
    }

    #[test]
    fn port_build_system_defaults_to_upstream_and_invalid_rejected() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Port, "legacy");
        opts.upstream_build_system = Some("make".to_string());
        assert_eq!(opts.resolved_build_system(), BuildSystem::Make);
        opts.upstream_build_system = Some("autotools".to_string());
        assert_eq!(opts.resolved_build_system(), BuildSystem::CMake);
        // Upstream value is normalized (trimmed/lowercase) in the context.
        let mut opts2 = ScaffoldOptions::new(TemplateKind::Port, "legacy");
        opts2.upstream_build_system = Some(" MAKE ".to_string());
        opts2.source_url = Some("https://example.invalid/legacy.git".to_string());
        assert_eq!(opts2.resolved_build_system(), BuildSystem::Make);
        let ctx2 = ScaffoldContext::build(
            &opts2,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx2.upstream_build_system, "make");
        assert!(
            ctx2.foundry_scaffold_command
                .contains("--upstream-build-system make"),
            "{}",
            ctx2.foundry_scaffold_command
        );
        assert!(
            ctx2.foundry_scaffold_command
                .contains("--source-url https://example.invalid/legacy.git"),
            "{}",
            ctx2.foundry_scaffold_command
        );
        let bad = ScaffoldOptions::new(TemplateKind::App, "int");
        let err =
            ScaffoldContext::build(&bad, &default_config(), &Detection::default(), "2026-12-15")
                .unwrap_err();
        assert!(err.to_string().contains("C keyword"), "{err}");
    }

    #[test]
    fn tera_context_renders_substitution_if_and_for() {
        let opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        let tera_ctx = ctx.to_tera_context();
        let tpl = "name={{ project_name_upper }} path={{ device_path }} arch={{ target_arch }}{% if with_slogger2 %} LOG{% endif %}{% for f in io_funcs %} {{ f }}{% endfor %}";
        let rendered = tera::Tera::one_off(tpl, &tera_ctx, false).unwrap();
        assert_eq!(
            rendered,
            "name=MYDRIVER path=/dev/mydriver arch=x86_64 LOG open close read write devctl"
        );
    }

    #[test]
    fn error_messages_name_the_rule() {
        let err = validate_project_name("9lives").unwrap_err().to_string();
        assert!(err.contains("invalid project name '9lives'"), "{err}");
        assert!(err.contains("try '_9lives'"), "{err}");
        let _ = PathBuf::new();
    }

    #[test]
    fn config_qnx_paths_fill_when_detection_missing() {
        let mut cfg = default_config();
        cfg.qnx.host_dir = Some(PathBuf::from("cfghost"));
        cfg.qnx.target_dir = Some(PathBuf::from("cfgtarget"));
        let opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        let ctx = ScaffoldContext::build(&opts, &cfg, &Detection::default(), "2026-12-15").unwrap();
        assert!(
            ctx.qnx_host_path.ends_with("cfghost"),
            "{}",
            ctx.qnx_host_path
        );
        assert!(
            ctx.qnx_target_path.ends_with("cfgtarget"),
            "{}",
            ctx.qnx_target_path
        );
        assert!(!ctx.qnx_paths_missing);
        // Detection still wins over config when both are set.
        let det = Detection {
            qnx_host: Some(PathBuf::from("dethost")),
            qnx_target: Some(PathBuf::from("dettarget")),
            ..Detection::default()
        };
        let ctx = ScaffoldContext::build(&opts, &cfg, &det, "2026-12-15").unwrap();
        assert!(
            ctx.qnx_host_path.ends_with("dethost"),
            "{}",
            ctx.qnx_host_path
        );
        assert!(
            ctx.qnx_target_path.ends_with("dettarget"),
            "{}",
            ctx.qnx_target_path
        );
    }

    #[test]
    fn exact_command_wins_over_rebuilt_command() {
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        opts.exact_command =
            Some("foundry --arch both scaffold app demo --without-slogger2".to_string());
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(
            ctx.foundry_scaffold_command,
            "foundry --arch both scaffold app demo --without-slogger2"
        );
        // A blank exact command falls back to the rebuilt one.
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        opts.exact_command = Some("   ".to_string());
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert!(ctx
            .foundry_scaffold_command
            .starts_with("foundry scaffold app demo"));
    }

    #[test]
    fn validate_context_rejects_bad_kind_specific_inputs() {
        let mut opts = ScaffoldOptions::new(TemplateKind::Resmgr, "mydriver");
        opts.device_path = Some("tmp/driver".to_string());
        let err = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap_err();
        assert!(err.to_string().contains("invalid device path"), "{err}");
        assert!(err.to_string().contains("/dev/"), "{err}");
        let mut opts = ScaffoldOptions::new(TemplateKind::Service, "svc");
        opts.channel_name = Some("bad channel!".to_string());
        let err = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap_err();
        assert!(err.to_string().contains("invalid channel name"), "{err}");
        let mut opts = ScaffoldOptions::new(TemplateKind::Port, "legacy");
        opts.upstream_build_system = Some("ninja".to_string());
        let err = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("unknown upstream build system"),
            "{err}"
        );
        assert!(err.to_string().contains("'ninja'"), "{err}");
        // Valid kind-specific inputs still build.
        let mut opts = ScaffoldOptions::new(TemplateKind::Port, "legacy");
        opts.upstream_build_system = Some("MESON".to_string());
        assert!(ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15"
        )
        .is_ok());
    }

    #[test]
    fn both_arch_context_has_empty_qemu_flags_and_x86_binary() {
        let mut opts = ScaffoldOptions::new(TemplateKind::App, "demo");
        opts.arch = Some(ScaffoldArch::Both);
        let ctx = ScaffoldContext::build(
            &opts,
            &default_config(),
            &Detection::default(),
            "2026-12-15",
        )
        .unwrap();
        assert_eq!(ctx.target_arch, ScaffoldArch::Both);
        assert_eq!(ctx.qemu_arch_flags, "");
        assert_eq!(ctx.qemu_binary, "qemu-system-x86_64");
    }
}
