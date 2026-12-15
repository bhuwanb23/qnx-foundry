//! `foundry scaffold` — generate a new QNX project from a template.
//!
//! The CLI only parses flags, detects the environment, prompts when it
//! must, and prints. All rendering logic lives in
//! `foundry_core::scaffold` (same split as `doctor`). Spec 3.2, 3.8.

use std::io::IsTerminal;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, Context, Result};
use clap::Args;
use foundry_core::doctor::Host;
use foundry_core::git::Git;
use foundry_core::proc::{CommandSpec, ProcessOutput, Runner, SystemRunner};
use foundry_core::scaffold::{
    engine, environment_problems, template_list, validate_project_name, BuildSystem, Detection,
    ScaffoldArch, ScaffoldContext, ScaffoldOptions, TemplateKind,
};

use super::Context as CmdContext;

#[derive(Args, Debug)]
pub struct ScaffoldArgs {
    /// Template family: app, resmgr, service, or port.
    pub template: Option<String>,

    /// Project name (becomes the directory and binary name).
    pub project_name: Option<String>,

    /// Author name for headers and README.
    #[arg(long)]
    pub author: Option<String>,

    /// Target architecture: x86_64, aarch64, or both.
    #[arg(long, value_name = "ARCH")]
    pub arch: Option<String>,

    /// Parent directory for the new project (default: current dir).
    #[arg(long, value_name = "DIR")]
    pub output: Option<PathBuf>,

    /// Do not run `git init` in the new project.
    #[arg(long)]
    pub no_git: bool,

    /// Skip the generated README.
    #[arg(long)]
    pub no_readme: bool,

    /// Build system to generate: cmake or make (default: cmake).
    #[arg(long, value_name = "SYSTEM")]
    pub build_system: Option<String>,

    /// Try to compile the generated project and report the result.
    #[arg(long)]
    pub build_test: bool,

    /// app: include slogger2 logging setup (default: yes).
    #[arg(long, action = clap::ArgAction::SetTrue, overrides_with = "without_slogger2")]
    pub with_slogger2: bool,

    /// app: omit slogger2 logging setup.
    #[arg(long, action = clap::ArgAction::SetTrue)]
    pub without_slogger2: bool,

    /// app: include POSIX signal handling boilerplate.
    #[arg(long)]
    pub with_signals: bool,

    /// app: include argument parsing boilerplate.
    #[arg(long)]
    pub with_args: bool,

    /// resmgr: filesystem path where it mounts (default: /dev/<name>).
    #[arg(long, value_name = "PATH")]
    pub device_path: Option<String>,

    /// resmgr: include the attribute store.
    #[arg(long)]
    pub with_attr: bool,

    /// resmgr: include ionotify support.
    #[arg(long)]
    pub with_notify: bool,

    /// service: nameserver channel name (default: project name).
    #[arg(long, value_name = "NAME")]
    pub channel_name: Option<String>,

    /// service: include pulse handling (default: yes).
    #[arg(long, action = clap::ArgAction::SetTrue, overrides_with = "without_pulse")]
    pub with_pulse: bool,

    /// service: omit pulse handling.
    #[arg(long, action = clap::ArgAction::SetTrue)]
    pub without_pulse: bool,

    /// service: include periodic timer boilerplate.
    #[arg(long)]
    pub with_timer: bool,

    /// port: upstream repository URL (documentation only).
    #[arg(long, value_name = "URL")]
    pub source_url: Option<String>,

    /// port: upstream build system (cmake, autotools, meson, make).
    #[arg(long, value_name = "SYSTEM")]
    pub upstream_build_system: Option<String>,
}

struct Plan {
    opts: ScaffoldOptions,
    root: PathBuf,
}

pub fn run(args: &ScaffoldArgs, ctx: &CmdContext) -> Result<i32> {
    let plan = resolve(args, ctx)?;
    // Step 1: validate name + output before any rendering.
    validate_project_name(&plan.opts.project_name)?;
    let parent = output_parent(&plan.root);
    validate_output(&parent)?;
    // Step 1 (cont.): an existing target needs an explicit choice.
    // Silent in JSON/quiet/non-interactive mode (hard error).
    let mut overwrite_existing = false;
    if plan.root.exists() {
        if is_interactive(ctx) {
            match prompt_existing_target(&plan.root)? {
                ExistingChoice::Abort => bail!("aborted; target directory already exists: {}", plan.root.display()),
                ExistingChoice::Overwrite => overwrite_existing = true,
                ExistingChoice::Rename(name) => bail!(
                    "target directory already exists: {}; try the new name '{name}' (re-run foundry scaffold)",
                    plan.root.display()
                ),
            }
        } else {
            bail!(
                "target directory already exists: {}; choose another --output or project name",
                plan.root.display()
            );
        }
    }
    // Step 2: lightweight environment check (SDP, qcc, QEMU). Never
    // blocks scaffold generation; interactive users may abort.
    let env_problems = check_environment(ctx, is_interactive(ctx))?;
    // Step 3 + 5: build context once, render all files.
    let include_readme = !plan.opts.no_readme;
    let sctx = plan.context(ctx)?;
    let files = engine::render_all(&sctx, include_readme).context("scaffold rendering failed")?;
    let labels: Vec<(String, String)> = files
        .iter()
        .map(|f| (f.rel.to_string_lossy().replace('\\', "/"), f.label.clone()))
        .collect();
    // Step 4 + 5d: write; clean up any partial tree on failure.
    if overwrite_existing {
        let _ = std::fs::remove_dir_all(&plan.root);
    }
    let written = engine::write_all(&plan.root, &files)?;
    let git_note = if plan.opts.no_git {
        "skipped (--no-git)".to_string()
    } else {
        init_git(&plan.root, &written, ctx).unwrap_or_else(|e| format!("failed: {e:#}"))
    };
    let build_note = if args.build_test {
        run_build_test(&plan.root, &plan.opts)
    } else {
        "not run (pass --build-test to try)".to_string()
    };
    print_report(ctx, &plan, &labels, &git_note, &build_note, &env_problems);
    Ok(0)
}

/// Builds options + root from flags (spec 3.3.4 order is in
/// `ScaffoldContext::build`; this fn only gathers flag values).
fn resolve(args: &ScaffoldArgs, ctx: &CmdContext) -> Result<Plan> {
    let interactive = is_interactive(ctx);
    let kind = match &args.template {
        Some(raw) => TemplateKind::from_str(raw).context("invalid template name")?,
        None if interactive => prompt_template()?,
        None => bail!(
            "missing template; valid templates:\n  {} (run 'foundry scaffold --help')",
            template_list()
        ),
    };
    let name = match &args.project_name {
        Some(raw) => raw.clone(),
        None if interactive => prompt_name()?,
        None => bail!("missing project name; usage: foundry scaffold <template> <project-name>"),
    };

    let mut opts = ScaffoldOptions::new(kind, &name);
    opts.exact_command = Some(
        std::env::args()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|a| {
                if a.contains(' ') || a.contains('"') {
                    format!("\"{}\"", a.replace('"', "\\\""))
                } else {
                    a
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    );
    opts.author = args.author.clone();
    opts.arch = match &args.arch {
        Some(raw) => Some(ScaffoldArch::from_str(raw).context("invalid --arch value")?),
        None => match &ctx.arch_raw {
            Some(raw) => Some(ScaffoldArch::from_str(raw).context("invalid --arch value")?),
            None => None,
        },
    };
    opts.output = args.output.clone();
    opts.no_git = args.no_git;
    opts.no_readme = args.no_readme;
    opts.build_system = match &args.build_system {
        Some(raw) => Some(BuildSystem::from_str(raw).context("invalid --build-system value")?),
        None => None,
    };
    opts.with_slogger2 = !args.without_slogger2;
    opts.with_signals = args.with_signals;
    opts.with_args = args.with_args;
    opts.device_path = args.device_path.clone();
    opts.with_attr = args.with_attr;
    opts.with_notify = args.with_notify;
    opts.channel_name = args.channel_name.clone();
    opts.with_pulse = !args.without_pulse;
    opts.with_timer = args.with_timer;
    opts.source_url = args.source_url.clone();
    opts.upstream_build_system = args.upstream_build_system.clone();

    let base = args
        .output
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let root = base.join(&name);
    Ok(Plan { opts, root })
}

impl Plan {
    fn context(&self, ctx: &CmdContext) -> Result<ScaffoldContext> {
        let det = detect(ctx);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        ScaffoldContext::build(&self.opts, &ctx.config, &det, &today)
            .context("invalid scaffold inputs")
    }
}

fn detect(ctx: &CmdContext) -> Detection {
    let host = ctx.config.qnx.host_dir.clone();
    let target = ctx.config.qnx.target_dir.clone();
    let version = foundry_core::sdp::detect_sdp_version(host.as_deref(), target.as_deref());
    let git_author = Git::discover()
        .ok()
        .and_then(|g| g.config_get(Path::new("."), "user.name", &[]));
    let system_user = std::env::var("USERNAME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::env::var("USER").ok().filter(|v| !v.trim().is_empty()));
    Detection {
        qnx_sdp_version: version,
        qnx_host: host,
        qnx_target: target,
        git_author_name: git_author,
        system_user_name: system_user,
    }
}

fn init_git(root: &Path, written: &[PathBuf], ctx: &CmdContext) -> Result<String> {
    let git = Git::discover().context("git is not on PATH")?;
    git.init(root)?;
    let rel: Vec<PathBuf> = written.to_vec();
    git.stage(root, &rel)?;
    let author = ctx.config.git.author_name.as_deref().map(|n| {
        (
            n.to_string(),
            ctx.config.git.author_email.clone().unwrap_or_default(),
        )
    });
    let author_ref = author
        .as_ref()
        .and_then(|(n, e)| (!e.is_empty()).then_some((n.as_str(), e.as_str())));
    git.commit(root, "chore: initial scaffold via foundry", author_ref)?;
    let _ = &rel;
    Ok("initial commit created (branch: main)".to_string())
}

/// Optional compile check (spec 3.8.2). Reports only; never fails the
/// scaffold, and cleans the build directory afterwards.
fn run_build_test(root: &Path, opts: &ScaffoldOptions) -> String {
    // A port scaffold has no upstream tree yet (the user copies it in
    // later), so there is nothing to compile. Say so instead of
    // configuring an empty wrapper and reporting nonsense.
    if opts.kind == TemplateKind::Port && !root.join("upstream").exists() {
        return "skipped: port scaffold has no upstream/ tree yet".to_string();
    }
    let runner = SystemRunner::new();
    futures_block(runner, root, opts)
}

fn futures_block(runner: SystemRunner, root: &Path, opts: &ScaffoldOptions) -> String {
    let build_dir = root.join("build");
    let rt_note = build_with(&runner, root, opts, &build_dir);
    let _ = std::fs::remove_dir_all(&build_dir);
    rt_note
}

fn build_failure(spec_desc: &str, out: &ProcessOutput) -> String {
    let mut text = format!(
        "Template generated but compile failed (exit {}) running {}.",
        out.exit_label(),
        spec_desc
    );
    text.push_str(
        " This may indicate an environment issue. Run `foundry doctor` to check your setup.",
    );
    let tail = |s: &str| -> String {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let lines: Vec<&str> = trimmed.lines().collect();
        let start = lines.len().saturating_sub(30);
        format!("\n--- build output ---\n{}", lines[start..].join("\n"))
    };
    text.push_str(&tail(&out.stdout));
    text.push_str(&tail(&out.stderr));
    text
}

fn build_with(
    runner: &SystemRunner,
    root: &Path,
    opts: &ScaffoldOptions,
    build_dir: &Path,
) -> String {
    let task = async {
        let toolchain_file = root.join("cmake").join("toolchain-qnx.cmake");
        let configure = CommandSpec::new("cmake")
            .arg("-S")
            .arg_path(root)
            .arg("-B")
            .arg_path(build_dir)
            .arg(format!(
                "-DCMAKE_TOOLCHAIN_FILE={}",
                toolchain_file.display()
            ))
            .cwd(root);
        let build = CommandSpec::new("cmake")
            .arg("--build")
            .arg_path(build_dir)
            .cwd(root);
        let make_spec = CommandSpec::new("make").cwd(root);
        let (first, second) = match opts.resolved_build_system() {
            BuildSystem::CMake => (configure, Some(build)),
            BuildSystem::Make => (make_spec, None),
        };
        let out = runner.run(&first).await;
        match out {
            Err(e) => format!("failed to start build: {e:#}"),
            Ok(o) if !o.success() => build_failure(&first.display(), &o),
            Ok(_) => match second {
                Some(spec) => match runner.run(&spec).await {
                    Ok(o) if o.success() => "passed: generated project compiles".to_string(),
                    Ok(o) => build_failure(&spec.display(), &o),
                    Err(e) => format!("failed to start build: {e:#}"),
                },
                None => "passed: generated project compiles".to_string(),
            },
        }
    };
    // The CLI runs inside a tokio runtime already.
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(task)),
        Err(_) => "build test needs the async runtime".to_string(),
    }
}

fn print_report(
    ctx: &CmdContext,
    plan: &Plan,
    labels: &[(String, String)],
    git_note: &str,
    build_note: &str,
    env_problems: &[String],
) {
    if ctx.json {
        let mut files = serde_json::Map::new();
        for (rel, label) in labels {
            files.insert(rel.clone(), serde_json::json!(label));
        }
        let doc = serde_json::json!({
            "tool": "foundry-scaffold",
            "template": plan.opts.kind.as_str(),
            "template_version": foundry_core::scaffold::TEMPLATE_VERSION,
            "project_name": plan.opts.project_name,
            "root": plan.root.to_string_lossy(),
            "files": files,
            "git": git_note,
            "build_test": build_note,
            "environment_problems": env_problems,
        });
        println!("{doc}");
        return;
    }
    if ctx.quiet {
        return;
    }
    println!(
        "Created {} project at {}",
        plan.opts.kind,
        plan.root.display()
    );
    println!(
        "Template version: {} (foundry {})",
        foundry_core::scaffold::TEMPLATE_VERSION,
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("Files:");
    for (rel, label) in labels {
        println!("  {rel:<36} {label}");
    }
    println!();
    if plan.opts.no_readme {
        println!("README: skipped (--no-readme)");
    }
    println!("Git: {git_note}");
    println!("Build test: {build_note}");
    println!();
    println!("Next steps:");
    println!("  1. cd {}", plan.root.display());
    let binary = foundry_core::scaffold::to_binary_name(&plan.opts.project_name);
    let bin_rel = match plan.opts.resolved_build_system() {
        BuildSystem::CMake => format!("build/{binary}"),
        BuildSystem::Make => {
            let arch = plan.opts.arch.unwrap_or_else(|| ctx.config.qnx.arch.into());
            let name = match arch {
                ScaffoldArch::Aarch64 => "aarch64",
                ScaffoldArch::Both | ScaffoldArch::X86_64 => "x86_64",
            };
            format!("build/{name}/{binary}")
        }
    };
    if plan.opts.kind == TemplateKind::Port {
        // A port builds the user's upstream tree, not a generated
        // binary. Point at the workbook and the qemu script instead.
        println!("  2. copy your upstream tree into upstream/ and follow PORTING.md");
        println!("  3. QNX_IMAGE=~/images/qnx800.qcow2 ./scripts/qemu-build-and-test.sh");
        println!();
        println!("Help: `foundry doctor` checks your QNX setup; see docs/plan/phase_3.md.");
        return;
    }
    match plan.opts.resolved_build_system() {
        BuildSystem::CMake => println!(
            "  2. cmake -S . -B build -DCMAKE_TOOLCHAIN_FILE=cmake/toolchain-qnx.cmake && cmake --build build"
        ),
        BuildSystem::Make => println!("  2. make"),
    }
    println!("  3. QNX_IMAGE=~/images/qnx800.qcow2 ./scripts/qemu-boot.sh");
    println!(
        "  4. scp -P 2222 {bin_rel} root@localhost:/tmp/ && ssh -p 2222 root@localhost /tmp/{binary}",
    );
    println!();
    println!("Help: `foundry doctor` checks your QNX setup; see docs/plan/phase_3.md.");
}

fn prompt_template() -> Result<TemplateKind> {
    println!("Which type of QNX project do you want to create?");
    println!();
    for (i, kind) in TemplateKind::all().iter().enumerate() {
        println!("  {}. {:<8} {}", i + 1, kind.as_str(), kind.description());
    }
    print!("\nEnter a number (1-4): ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let pick = line.trim();
    TemplateKind::all()
        .get(pick.parse::<usize>().unwrap_or(0).saturating_sub(1))
        .copied()
        .ok_or_else(|| anyhow::anyhow!("choose a number from 1 to 4"))
}

fn prompt_name() -> Result<String> {
    print!("Project name: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let name = line.trim().to_string();
    if name.is_empty() {
        bail!("project name must not be empty");
    }
    Ok(name)
}

// --- Spec 3.8.1 step 1 and step 2 helpers ---

fn is_interactive(ctx: &CmdContext) -> bool {
    !ctx.json && !ctx.quiet && std::io::stdin().is_terminal()
}

fn output_parent(root: &Path) -> PathBuf {
    match root.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Step 1: output directory must exist and be writable.
fn validate_output(parent: &Path) -> Result<()> {
    let meta = std::fs::metadata(parent)
        .with_context(|| format!("output directory does not exist: {}", parent.display()))?;
    if !meta.is_dir() {
        bail!("output is not a directory: {}", parent.display());
    }
    let probe = parent.join(".foundry-write-probe");
    match std::fs::write(&probe, "") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => bail!(
            "output directory is not writable: {} ({e})",
            parent.display()
        ),
    }
}

enum ExistingChoice {
    Abort,
    Overwrite,
    Rename(String),
}

fn prompt_existing_target(root: &Path) -> Result<ExistingChoice> {
    println!("Target directory already exists: {}", root.display());
    println!("  [o] overwrite it (delete the old directory)");
    println!("  [r] rename - enter a new project name");
    println!("  [a] abort");
    print!("Choose [o/r/a]: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    match line.trim().to_ascii_lowercase().as_str() {
        "o" | "overwrite" => Ok(ExistingChoice::Overwrite),
        "r" | "rename" => {
            let name = prompt_name()?;
            Ok(ExistingChoice::Rename(name))
        }
        _ => Ok(ExistingChoice::Abort),
    }
}

/// Step 2: lightweight doctor subset (SDP, qcc, QEMU). Never blocks
/// scaffold generation: interactive users may abort; everyone else
/// gets a warning on stderr and generation continues.
fn check_environment(ctx: &CmdContext, interactive: bool) -> Result<Vec<String>> {
    let host = Host::system(&ctx.config);
    let sdp_present = ctx.config.qnx.host_dir.is_some()
        && ctx
            .config
            .qnx
            .host_dir
            .as_ref()
            .map(|p| p.exists())
            .unwrap_or(false)
        || foundry_core::sdp::detect_sdp_version(
            ctx.config.qnx.host_dir.as_deref(),
            ctx.config.qnx.target_dir.as_deref(),
        )
        .is_some();
    let qcc_found = host.find("qcc").is_some()
        || ctx
            .config
            .qnx
            .host_dir
            .as_ref()
            .map(|d| d.join("usr/bin/qcc").exists() || d.join("usr/bin/qcc.exe").exists())
            .unwrap_or(false);
    let qemu_bin = ctx.config.qemu.qemu_x86_64.to_string_lossy();
    let qemu_found = host.find(&qemu_bin).is_some() || Path::new(qemu_bin.as_ref()).exists();
    let problems = environment_problems(sdp_present, qcc_found, qemu_found);
    if problems.is_empty() {
        return Ok(problems);
    }
    // JSON/quiet output stays clean: problems ride in the report, not
    // on stdout/stderr (spec 2.13.1 one-JSON-object rule).
    if ctx.json || ctx.quiet {
        return Ok(problems);
    }
    eprintln!("Environment check found problems:");
    for p in &problems {
        eprintln!("  - {p}");
    }
    if interactive {
        print!("Continue anyway? [y/N]: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        let answer = line.trim().to_ascii_lowercase();
        if answer != "y" && answer != "yes" {
            bail!("aborted; fix the environment above (run `foundry doctor`) or re-run to continue anyway");
        }
    }
    Ok(problems)
}
