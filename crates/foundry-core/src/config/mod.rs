//! Four-layer configuration: defaults, file, environment, command line.
//!
//! Resolution order (later wins):
//! 1. Built-in defaults in this module.
//! 2. `config.toml` in the platform config directory (or `$FOUNDRY_CONFIG`).
//!    A missing file is not an error.
//! 3. `$QNX_HOST` / `$QNX_TARGET` / `$QNX_LICENSE`, but only to fill values
//!    that are still unset, then `FOUNDRY_*` variables.
//! 4. Command line flags.
//!
//! The result is immutable, fully expanded, and cheap to clone, so it can be
//! shared with async tasks.

pub mod expand;
pub mod template;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

pub use template::CONFIG_TEMPLATE;

use crate::paths::Paths;

/// Target CPU architecture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    /// 64-bit x86 (the default).
    #[default]
    #[serde(rename = "x86_64")]
    X86_64,
    /// 64-bit ARM, little-endian.
    #[serde(rename = "aarch64")]
    Aarch64,
}

impl Arch {
    /// Short name used in config files, file names, and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Arch {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "x86_64" | "x86-64" | "amd64" => Ok(Arch::X86_64),
            "aarch64" | "arm64" => Ok(Arch::Aarch64),
            other => bail!("unknown architecture '{other}'; use x86_64 or aarch64"),
        }
    }
}

/// How the porter fixes a problem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    /// Rewrite the source file (the default).
    #[default]
    Patch,
    /// Keep the source and link against `libqnxcompat`.
    Shim,
}

impl fmt::Display for Strategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Strategy::Patch => "patch",
            Strategy::Shim => "shim",
        })
    }
}

impl FromStr for Strategy {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "patch" => Ok(Strategy::Patch),
            "shim" => Ok(Strategy::Shim),
            other => bail!("unknown strategy '{other}'; use patch or shim"),
        }
    }
}

/// Where command output goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    /// Coloured text for a terminal (the default).
    #[default]
    Human,
    /// One JSON document on stdout.
    Json,
    /// Errors only.
    Quiet,
}

impl FromStr for OutputFormat {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "human" | "text" => Ok(OutputFormat::Human),
            "json" => Ok(OutputFormat::Json),
            "quiet" | "silent" => Ok(OutputFormat::Quiet),
            other => bail!("unknown output format '{other}'; use human, json, or quiet"),
        }
    }
}

/// Colour policy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorChoice {
    /// Colour when stdout is a terminal and `NO_COLOR` is unset (the default).
    #[default]
    Auto,
    /// Always colour.
    Always,
    /// Never colour.
    Never,
}

impl ColorChoice {
    /// Resolves the policy, honouring `NO_COLOR` and non-terminal output.
    pub fn enabled(self, no_color: bool, is_terminal: bool) -> bool {
        match self {
            ColorChoice::Always => !no_color,
            ColorChoice::Never => false,
            ColorChoice::Auto => !no_color && is_terminal,
        }
    }
}

impl FromStr for ColorChoice {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(ColorChoice::Auto),
            "always" | "yes" => Ok(ColorChoice::Always),
            "never" | "no" => Ok(ColorChoice::Never),
            other => bail!("unknown colour choice '{other}'; use auto, always, or never"),
        }
    }
}

/// Log verbosity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Failures only.
    Error,
    /// Failures and warnings (the default).
    #[default]
    Warn,
    /// Normal progress.
    Info,
    /// Detailed progress.
    Debug,
    /// Every internal step.
    Trace,
}

impl Level {
    /// Increases verbosity by `steps`, capped at trace.
    pub fn more_verbose(self, steps: u8) -> Level {
        let order = [
            Level::Error,
            Level::Warn,
            Level::Info,
            Level::Debug,
            Level::Trace,
        ];
        let index = order.iter().position(|l| *l == self).unwrap_or(1);
        order[(index + steps as usize).min(order.len() - 1)]
    }

    /// Lowercase name used in config files and logs.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
            Level::Trace => "trace",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Level {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(Level::Error),
            "warn" | "warning" => Ok(Level::Warn),
            "info" => Ok(Level::Info),
            "debug" => Ok(Level::Debug),
            "trace" => Ok(Level::Trace),
            other => bail!("unknown log level '{other}'; use error, warn, info, debug, or trace"),
        }
    }
}

/// QNX SDP settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QnxConfig {
    /// SDP 8.0 installation root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sdp_root: Option<PathBuf>,
    /// Host tools directory (normally `$QNX_HOST`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_dir: Option<PathBuf>,
    /// Target sysroot (normally `$QNX_TARGET`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_dir: Option<PathBuf>,
    /// Licence file path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_file: Option<PathBuf>,
    /// Default target architecture.
    pub arch: Arch,
    /// Target variant. QNX 8.0 is little-endian only.
    pub variant: String,
}

impl Default for QnxConfig {
    fn default() -> Self {
        Self {
            sdp_root: None,
            host_dir: None,
            target_dir: None,
            license_file: None,
            arch: Arch::default(),
            variant: "le".to_string(),
        }
    }
}

/// QEMU settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QemuConfig {
    /// x86_64 emulator binary.
    #[serde(alias = "x86_64_binary")]
    pub qemu_x86_64: PathBuf,
    /// aarch64 emulator binary.
    #[serde(alias = "aarch64_binary")]
    pub qemu_aarch64: PathBuf,
    /// Default disk image.
    #[serde(alias = "default_image", skip_serializing_if = "Option::is_none")]
    pub image: Option<PathBuf>,
    /// RAM per instance, in MB.
    pub memory_mb: u32,
    /// Base SSH port; the manager increments to the next free port.
    pub ssh_port: u16,
    /// Run without a graphical window.
    pub headless: bool,
    /// Default architecture when neither the command line nor the image
    /// determines one (Phase 8, spec 8.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_arch: Option<Arch>,
    /// Path to the aarch64 UEFI firmware (EDK2) passed to QEMU as `-bios`
    /// (Phase 8, spec 8.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aarch64_bios_path: Option<PathBuf>,
    /// Default RAM in MiB for `foundry qemu boot` when `--memory` is
    /// absent (Phase 8, spec 8.13). Falls back to 512 MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_memory_mb: Option<u32>,
    /// Default SSH-readiness timeout in seconds for `qemu boot` when
    /// `--timeout` is absent (spec 8.13). Falls back to 60.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_timeout_s: Option<u64>,
    /// Default SSH username for guest operations when `--user` is absent
    /// (spec 8.13). Falls back to `ssh.user`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_user: Option<String>,
    /// Extra QEMU flags appended to every boot command, after the
    /// computed flags and before `--qemu-flag` values (spec 8.13).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_flags: Vec<String>,
    /// Shared with the log analyzer: default error burst threshold for
    /// `foundry analyze logs` when `--burst-threshold` is absent
    /// (spec 8.13). Falls back to 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_threshold: Option<u32>,
}

impl Default for QemuConfig {
    fn default() -> Self {
        Self {
            qemu_x86_64: PathBuf::from("qemu-system-x86_64"),
            qemu_aarch64: PathBuf::from("qemu-system-aarch64"),
            image: None,
            memory_mb: 2048,
            ssh_port: 2222,
            headless: true,
            default_arch: None,
            aarch64_bios_path: None,
            default_memory_mb: None,
            default_timeout_s: None,
            default_user: None,
            extra_flags: Vec::new(),
            burst_threshold: None,
        }
    }
}

impl QemuConfig {
    /// Emulator binary for `arch`.
    pub fn binary_for(&self, arch: Arch) -> &Path {
        match arch {
            Arch::X86_64 => &self.qemu_x86_64,
            Arch::Aarch64 => &self.qemu_aarch64,
        }
    }
}

/// SSH settings for the local QEMU guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SshConfig {
    /// Guest user name.
    pub user: String,
    /// Private key file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<PathBuf>,
    /// Connection timeout in seconds.
    pub connect_timeout_secs: u64,
    /// Connection attempts before giving up.
    pub retries: u32,
}

impl Default for SshConfig {
    fn default() -> Self {
        Self {
            user: "root".to_string(),
            key: None,
            connect_timeout_secs: 10,
            retries: 3,
        }
    }
}

/// Porting loop settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PortConfig {
    /// Maximum auto-fix iterations.
    pub max_iterations: u32,
    /// Fix strategy.
    pub strategy: Strategy,
    /// Boot QEMU after a successful build.
    pub boot_qemu_after: bool,
    /// Run smoke tests after deploy.
    pub run_smoke_tests: bool,
}

impl Default for PortConfig {
    fn default() -> Self {
        Self {
            max_iterations: 8,
            strategy: Strategy::default(),
            boot_qemu_after: false,
            run_smoke_tests: true,
        }
    }
}

/// Output settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// Output format.
    pub format: OutputFormat,
    /// Colour policy.
    pub color: ColorChoice,
    /// Log level.
    pub log_level: Level,
    /// Directory for written reports.
    pub report_dir: PathBuf,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            format: OutputFormat::Human,
            color: ColorChoice::default(),
            log_level: Level::Warn,
            report_dir: PathBuf::from("reports"),
        }
    }
}

/// Git settings for generated commits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitConfig {
    /// Commit author name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    /// Commit author email.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_email: Option<String>,
    /// Push generated branches to origin.
    pub auto_push: bool,
    /// Clone with depth 1.
    pub shallow: bool,
}

impl Default for GitConfig {
    fn default() -> Self {
        Self {
            author_name: None,
            author_email: None,
            auto_push: false,
            shallow: true,
        }
    }
}

/// The parsed contents of `config.toml`. Every field is optional on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConfigFile {
    /// `[qnx]` section.
    pub qnx: QnxConfig,
    /// `[qemu]` section.
    pub qemu: QemuConfig,
    /// `[ssh]` section.
    pub ssh: SshConfig,
    /// `[port]` section.
    pub port: PortConfig,
    /// `[output]` section.
    pub output: OutputConfig,
    /// `[git]` section.
    pub git: GitConfig,
}

/// Where each value came from, for `config show` and bug reports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigSource {
    /// Config file that was read, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// True when a config file existed and parsed.
    pub file_loaded: bool,
    /// Environment variables that overrode something.
    pub env_overrides: Vec<String>,
    /// Command line flags that overrode something.
    pub cli_overrides: Vec<String>,
}

/// Fully resolved configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// `[qnx]` settings.
    pub qnx: QnxConfig,
    /// `[qemu]` settings.
    pub qemu: QemuConfig,
    /// `[ssh]` settings.
    pub ssh: SshConfig,
    /// `[port]` settings.
    pub port: PortConfig,
    /// `[output]` settings.
    pub output: OutputConfig,
    /// `[git]` settings.
    pub git: GitConfig,
    /// Provenance of the values.
    #[serde(skip)]
    pub source: ConfigSource,
}

/// Command line values that override the config file and environment.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// Explicit config file path (`--config`).
    pub config_path: Option<PathBuf>,
    /// `--arch`
    pub arch: Option<Arch>,
    /// `--json` / `--quiet`
    pub format: Option<OutputFormat>,
    /// `-v` / `-vv` / `-vvv`
    pub log_level: Option<Level>,
    /// `--report-dir`
    pub report_dir: Option<PathBuf>,
}

/// Severity of a configuration issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    /// The tool cannot work with this setting.
    Error,
    /// The tool works, but the setting looks wrong.
    Warning,
}

/// One problem found by [`Config::validate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    /// Config key, for example `qemu.image`.
    pub setting: String,
    /// What is wrong.
    pub problem: String,
    /// What to do about it.
    pub fix: String,
    /// How serious it is.
    pub severity: IssueSeverity,
}

impl Issue {
    fn error(setting: &str, problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            setting: setting.to_string(),
            problem: problem.into(),
            fix: fix.into(),
            severity: IssueSeverity::Error,
        }
    }

    fn warning(setting: &str, problem: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            setting: setting.to_string(),
            problem: problem.into(),
            fix: fix.into(),
            severity: IssueSeverity::Warning,
        }
    }
}

/// Result of checking a resolved config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    /// All issues found, errors first.
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    /// True when there are no errors (warnings allowed).
    pub fn is_ok(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|i| i.severity == IssueSeverity::Error)
    }

    /// Count of errors.
    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .count()
    }
}

impl Config {
    /// Builds a config from parsed file sections, keeping defaults for the rest.
    pub fn from_sections(file: ConfigFile) -> Self {
        Self {
            qnx: file.qnx,
            qemu: file.qemu,
            ssh: file.ssh,
            port: file.port,
            output: file.output,
            git: file.git,
            source: ConfigSource::default(),
        }
    }

    /// Loads the config using the real environment and platform paths.
    pub fn load() -> Result<Self> {
        Self::load_with(&Overrides::default())
    }

    /// Loads the config with the given command line overrides.
    pub fn load_with(overrides: &Overrides) -> Result<Self> {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let paths = Paths::platform();
        Self::resolve(&paths, overrides, &env)
    }

    /// Loads the config from explicit paths and an explicit environment.
    ///
    /// Tests use this to avoid touching the real home directory.
    pub fn resolve(
        paths: &Paths,
        overrides: &Overrides,
        env: &BTreeMap<String, String>,
    ) -> Result<Self> {
        let config_path = overrides
            .config_path
            .clone()
            .or_else(|| env_get(env, "FOUNDRY_CONFIG").map(PathBuf::from))
            .unwrap_or_else(|| paths.config_file());

        let mut config = Config::default();
        let mut source = ConfigSource::default();

        if config_path.is_file() {
            let text = std::fs::read_to_string(&config_path)
                .with_context(|| format!("could not read config file {}", config_path.display()))?;
            let file: ConfigFile = toml::from_str(&text).with_context(|| {
                format!(
                    "invalid TOML in {} (check keys and value types)",
                    config_path.display()
                )
            })?;
            config = Config::from_sections(file);
            source.file = Some(config_path.clone());
            source.file_loaded = true;
        } else {
            source.file = Some(config_path.clone());
        }

        // QNX_* variables fill still-unset values, before FOUNDRY_* overrides.
        if config.qnx.host_dir.is_none() {
            config.qnx.host_dir = env_get(env, "QNX_HOST").map(PathBuf::from);
        }
        if config.qnx.target_dir.is_none() {
            config.qnx.target_dir = env_get(env, "QNX_TARGET").map(PathBuf::from);
        }
        if config.qnx.license_file.is_none() {
            config.qnx.license_file = env_get(env, "QNX_LICENSE").map(PathBuf::from);
        }

        source.env_overrides = config.apply_env(env)?;
        source.cli_overrides = config.apply_overrides(overrides);
        config.expand_paths(env);

        // --json and --quiet win over the config file and environment.
        if let Some(format) = overrides.format {
            if config.output.format != format {
                config.output.format = format;
            }
        }
        if env_get(env, "NO_COLOR").is_some() {
            config.output.color = ColorChoice::Never;
        }

        config.source = source;
        Ok(config)
    }

    fn apply_env(&mut self, env: &BTreeMap<String, String>) -> Result<Vec<String>> {
        let mut applied = Vec::new();

        macro_rules! set_str {
            ($key:literal, $field:expr, $name:literal) => {
                if let Some(raw) = env_get(env, $key) {
                    $field = Some(PathBuf::from(raw));
                    applied.push($name.to_string());
                }
            };
        }

        if let Some(raw) = env_get(env, "FOUNDRY_QNX_SDP_ROOT") {
            self.qnx.sdp_root = Some(PathBuf::from(raw));
            applied.push("qnx.sdp_root".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QNX_HOST_DIR") {
            self.qnx.host_dir = Some(PathBuf::from(raw));
            applied.push("qnx.host_dir".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QNX_TARGET_DIR") {
            self.qnx.target_dir = Some(PathBuf::from(raw));
            applied.push("qnx.target_dir".into());
        }
        set_str!(
            "FOUNDRY_QNX_LICENSE_FILE",
            self.qnx.license_file,
            "qnx.license_file"
        );
        if let Some(raw) = env_get(env, "FOUNDRY_QNX_ARCH") {
            self.qnx.arch = raw.parse().with_context(|| "FOUNDRY_QNX_ARCH")?;
            applied.push("qnx.arch".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QNX_VARIANT") {
            self.qnx.variant = raw.to_string();
            applied.push("qnx.variant".into());
        }

        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_X86_64") {
            self.qemu.qemu_x86_64 = PathBuf::from(raw);
            applied.push("qemu.qemu_x86_64".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_AARCH64") {
            self.qemu.qemu_aarch64 = PathBuf::from(raw);
            applied.push("qemu.qemu_aarch64".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_IMAGE") {
            self.qemu.image = Some(PathBuf::from(raw));
            applied.push("qemu.image".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_MEMORY_MB") {
            self.qemu.memory_mb = parse_num(raw, "FOUNDRY_QEMU_MEMORY_MB")?;
            applied.push("qemu.memory_mb".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_SSH_PORT") {
            self.qemu.ssh_port = parse_num(raw, "FOUNDRY_QEMU_SSH_PORT")?;
            applied.push("qemu.ssh_port".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_QEMU_HEADLESS") {
            self.qemu.headless = parse_bool(raw, "FOUNDRY_QEMU_HEADLESS")?;
            applied.push("qemu.headless".into());
        }

        if let Some(raw) = env_get(env, "FOUNDRY_SSH_USER") {
            self.ssh.user = raw.to_string();
            applied.push("ssh.user".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_SSH_KEY") {
            self.ssh.key = Some(PathBuf::from(raw));
            applied.push("ssh.key".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_SSH_CONNECT_TIMEOUT_SECS") {
            self.ssh.connect_timeout_secs = parse_num(raw, "FOUNDRY_SSH_CONNECT_TIMEOUT_SECS")?;
            applied.push("ssh.connect_timeout_secs".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_SSH_RETRIES") {
            self.ssh.retries = parse_num(raw, "FOUNDRY_SSH_RETRIES")?;
            applied.push("ssh.retries".into());
        }

        if let Some(raw) = env_get(env, "FOUNDRY_PORT_MAX_ITERATIONS") {
            self.port.max_iterations = parse_num(raw, "FOUNDRY_PORT_MAX_ITERATIONS")?;
            applied.push("port.max_iterations".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_PORT_STRATEGY") {
            self.port.strategy = raw.parse().with_context(|| "FOUNDRY_PORT_STRATEGY")?;
            applied.push("port.strategy".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_PORT_BOOT_QEMU_AFTER") {
            self.port.boot_qemu_after = parse_bool(raw, "FOUNDRY_PORT_BOOT_QEMU_AFTER")?;
            applied.push("port.boot_qemu_after".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_PORT_RUN_SMOKE_TESTS") {
            self.port.run_smoke_tests = parse_bool(raw, "FOUNDRY_PORT_RUN_SMOKE_TESTS")?;
            applied.push("port.run_smoke_tests".into());
        }

        // FOUNDRY_OUTPUT is the spec name (2.13.1); FOUNDRY_OUTPUT_FORMAT
        // is the older name. Both set the same format.
        if let Some(raw) =
            env_get(env, "FOUNDRY_OUTPUT").or_else(|| env_get(env, "FOUNDRY_OUTPUT_FORMAT"))
        {
            self.output.format = raw.parse().with_context(|| "FOUNDRY_OUTPUT")?;
            applied.push("output.format".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_OUTPUT_COLOR") {
            self.output.color = raw.parse().with_context(|| "FOUNDRY_OUTPUT_COLOR")?;
            applied.push("output.color".into());
        }
        if let Some(raw) =
            env_get(env, "FOUNDRY_LOG").or_else(|| env_get(env, "FOUNDRY_OUTPUT_LOG_LEVEL"))
        {
            self.output.log_level = raw.parse().with_context(|| "FOUNDRY_LOG")?;
            applied.push("output.log_level".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_OUTPUT_REPORT_DIR") {
            self.output.report_dir = PathBuf::from(raw);
            applied.push("output.report_dir".into());
        }

        if let Some(raw) = env_get(env, "FOUNDRY_GIT_AUTHOR_NAME") {
            self.git.author_name = Some(raw.to_string());
            applied.push("git.author_name".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_GIT_AUTHOR_EMAIL") {
            self.git.author_email = Some(raw.to_string());
            applied.push("git.author_email".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_GIT_AUTO_PUSH") {
            self.git.auto_push = parse_bool(raw, "FOUNDRY_GIT_AUTO_PUSH")?;
            applied.push("git.auto_push".into());
        }
        if let Some(raw) = env_get(env, "FOUNDRY_GIT_SHALLOW") {
            self.git.shallow = parse_bool(raw, "FOUNDRY_GIT_SHALLOW")?;
            applied.push("git.shallow".into());
        }

        Ok(applied)
    }

    fn apply_overrides(&mut self, overrides: &Overrides) -> Vec<String> {
        let mut applied = Vec::new();
        if let Some(arch) = overrides.arch {
            self.qnx.arch = arch;
            applied.push("qnx.arch".into());
        }
        if let Some(level) = overrides.log_level {
            self.output.log_level = level;
            applied.push("output.log_level".into());
        }
        if let Some(dir) = &overrides.report_dir {
            self.output.report_dir = dir.clone();
            applied.push("output.report_dir".into());
        }
        applied
    }

    fn expand_paths(&mut self, env: &BTreeMap<String, String>) {
        let home = crate::paths::home_dir();
        let home = home.as_deref();
        let rewrite = |path: &mut Option<PathBuf>| {
            if let Some(raw) = path.as_deref() {
                if let Ok(expanded) = expand::expand(&raw.to_string_lossy(), env, home) {
                    *path = Some(expanded);
                }
            }
        };
        rewrite(&mut self.qnx.sdp_root);
        rewrite(&mut self.qnx.host_dir);
        rewrite(&mut self.qnx.target_dir);
        rewrite(&mut self.qnx.license_file);
        rewrite(&mut self.qemu.image);
        rewrite(&mut self.ssh.key);

        let plain = |path: &mut PathBuf| {
            if let Ok(expanded) = expand::expand(&path.to_string_lossy(), env, home) {
                *path = expanded;
            }
        };
        plain(&mut self.qemu.qemu_x86_64);
        plain(&mut self.qemu.qemu_aarch64);
        plain(&mut self.output.report_dir);
    }

    /// Checks that referenced paths exist and values are in range.
    ///
    /// Never fails: a config with issues is still usable for `config show`.
    pub fn validate(&self) -> ValidationReport {
        let mut issues = Vec::new();

        for (setting, value) in [
            ("qnx.sdp_root", &self.qnx.sdp_root),
            ("qnx.host_dir", &self.qnx.host_dir),
            ("qnx.target_dir", &self.qnx.target_dir),
            ("qnx.license_file", &self.qnx.license_file),
            ("qemu.image", &self.qemu.image),
            ("ssh.key", &self.ssh.key),
        ] {
            if let Some(path) = value {
                if !path.exists() {
                    issues.push(Issue::error(
                        setting,
                        format!("path does not exist: {}", path.display()),
                        "check the path, or source the QNX SDP environment script",
                    ));
                }
            }
        }

        if self.qnx.variant != "le" {
            issues.push(Issue::warning(
                "qnx.variant",
                format!(
                    "'{}' is not 'le'; QNX 8.0 is little-endian only",
                    self.qnx.variant
                ),
                "set qnx.variant = \"le\"",
            ));
        }

        if let Some(host) = &self.qnx.host_dir {
            let qcc = host.join("usr").join("bin").join("qcc");
            if host.exists() && !qcc.exists() && !qcc.with_extension("exe").exists() {
                issues.push(Issue::warning(
                    "qnx.host_dir",
                    format!("qcc not found under {}", qcc.display()),
                    "check that host_dir points at the QNX SDP 8.0 host tree",
                ));
            }
        } else {
            issues.push(Issue::warning(
                "qnx.host_dir",
                "not set; qcc and QEMU features cannot work",
                "source the SDP environment script (sets QNX_HOST) or set qnx.host_dir",
            ));
        }

        if !(256..=131_072).contains(&self.qemu.memory_mb) {
            issues.push(Issue::error(
                "qemu.memory_mb",
                format!("{} MB is out of range", self.qemu.memory_mb),
                "use a value between 256 and 131072",
            ));
        }

        if self.qemu.ssh_port < 1024 {
            issues.push(Issue::error(
                "qemu.ssh_port",
                format!("{} is a privileged port", self.qemu.ssh_port),
                "use a port of 1024 or higher, for example 2222",
            ));
        }

        if self.ssh.retries > 10 {
            issues.push(Issue::warning(
                "ssh.retries",
                format!("{} retries is a lot", self.ssh.retries),
                "use 3 to 5 retries",
            ));
        }

        if !(1..=50).contains(&self.port.max_iterations) {
            issues.push(Issue::error(
                "port.max_iterations",
                format!("{} is out of range", self.port.max_iterations),
                "use a value between 1 and 50",
            ));
        }

        match (&self.git.author_name, &self.git.author_email) {
            (Some(_), None) | (None, Some(_)) => issues.push(Issue::warning(
                "git.author_name",
                "name and email must be set together",
                "set both git.author_name and git.author_email, or neither",
            )),
            _ => {}
        }

        ValidationReport { issues }
    }

    /// Renders the resolved config as TOML (used by `config show`).
    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).context("could not render config as TOML")
    }
}

fn env_get<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str).filter(|v| !v.is_empty())
}

fn parse_num<T: FromStr>(raw: &str, key: &str) -> Result<T>
where
    T::Err: fmt::Display,
{
    raw.trim()
        .parse()
        .map_err(|e| anyhow::anyhow!("{key}: '{raw}' is not a valid number ({e})"))
}

fn parse_bool(raw: &str, key: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => bail!("{key}: '{other}' is not a boolean; use true or false"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn resolve_with(file: Option<&str>, pairs: &[(&str, &str)]) -> (Config, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        if let Some(text) = file {
            std::fs::create_dir_all(&paths.config_dir).unwrap();
            std::fs::write(paths.config_file(), text).unwrap();
        }
        let overrides = Overrides::default();
        let config = Config::resolve(&paths, &overrides, &env(pairs)).unwrap();
        (config, dir)
    }

    #[test]
    fn defaults_are_sane() {
        let config = Config::default();
        assert_eq!(config.qnx.arch, Arch::X86_64);
        assert_eq!(config.qemu.memory_mb, 2048);
        assert_eq!(config.qemu.ssh_port, 2222);
        assert_eq!(config.ssh.user, "root");
        assert_eq!(config.port.max_iterations, 8);
        assert_eq!(config.output.format, OutputFormat::Human);
        assert_eq!(config.output.log_level, Level::Warn);
        assert!(!config.git.auto_push);
    }

    #[test]
    fn foundry_output_format_env_sets_json() {
        // Spec 2.13.1: FOUNDRY_OUTPUT=json turns on JSON mode, so the
        // resolved format must be Json (the CLI reads format from config).
        let (config, _dir) = resolve_with(None, &[("FOUNDRY_OUTPUT_FORMAT", "json")]);
        assert_eq!(config.output.format, OutputFormat::Json);
        let (config, _dir) = resolve_with(None, &[("FOUNDRY_OUTPUT_FORMAT", "human")]);
        assert_eq!(config.output.format, OutputFormat::Human);
        // Spec 2.13.1 name as well.
        let (config, _dir) = resolve_with(None, &[("FOUNDRY_OUTPUT", "json")]);
        assert_eq!(config.output.format, OutputFormat::Json);
    }

    #[test]
    fn missing_file_falls_back_to_defaults() {
        let (config, _dir) = resolve_with(None, &[]);
        assert!(!config.source.file_loaded);
        assert_eq!(config.qnx.arch, Arch::X86_64);
    }

    #[test]
    fn file_overrides_defaults() {
        let (config, _dir) = resolve_with(Some("[qemu]\nmemory_mb = 4096\nssh_port = 2300\n"), &[]);
        assert!(config.source.file_loaded);
        assert_eq!(config.qemu.memory_mb, 4096);
        assert_eq!(config.qemu.ssh_port, 2300);
        assert_eq!(config.qnx.arch, Arch::X86_64);
    }

    #[test]
    fn env_overrides_file() {
        let (config, _dir) = resolve_with(
            Some("[qemu]\nmemory_mb = 4096\n"),
            &[("FOUNDRY_QEMU_MEMORY_MB", "8192")],
        );
        assert_eq!(config.qemu.memory_mb, 8192);
        assert!(config
            .source
            .env_overrides
            .contains(&"qemu.memory_mb".to_string()));
    }

    #[test]
    fn spec13_qemu_keys_and_aliases_parse() {
        let (config, _dir) = resolve_with(
            Some(
                "[qemu]\n\
                 default_image = \"img.qcow2\"\n\
                 x86_64_binary = \"/opt/qemu/bin/qemu-system-x86_64\"\n\
                 default_memory_mb = 1024\n\
                 default_timeout_s = 90\n\
                 default_user = \"qnx\"\n\
                 burst_threshold = 25\n\
                 extra_flags = [\"-snapshot\"]\n",
            ),
            &[],
        );
        assert_eq!(
            config.qemu.image.as_deref(),
            Some(std::path::Path::new("img.qcow2"))
        );
        assert_eq!(
            config.qemu.qemu_x86_64,
            std::path::PathBuf::from("/opt/qemu/bin/qemu-system-x86_64")
        );
        assert_eq!(config.qemu.default_memory_mb, Some(1024));
        assert_eq!(config.qemu.default_timeout_s, Some(90));
        assert_eq!(config.qemu.default_user.as_deref(), Some("qnx"));
        assert_eq!(config.qemu.burst_threshold, Some(25));
        assert_eq!(config.qemu.extra_flags, vec!["-snapshot".to_string()]);
    }

    #[test]
    fn cli_overrides_env() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        let overrides = Overrides {
            arch: Some(Arch::Aarch64),
            ..Overrides::default()
        };
        let config =
            Config::resolve(&paths, &overrides, &env(&[("FOUNDRY_QNX_ARCH", "x86_64")])).unwrap();
        assert_eq!(config.qnx.arch, Arch::Aarch64);
    }

    #[test]
    fn qnx_env_fills_unset_paths_only() {
        let (config, _dir) = resolve_with(None, &[("QNX_HOST", "/opt/qnx/host")]);
        assert_eq!(config.qnx.host_dir, Some(PathBuf::from("/opt/qnx/host")));

        let (config, _dir) = resolve_with(
            Some("[qnx]\nhost_dir = \"/from/file\"\n"),
            &[("QNX_HOST", "/opt/qnx/host")],
        );
        assert_eq!(config.qnx.host_dir, Some(PathBuf::from("/from/file")));
    }

    #[test]
    fn paths_expand_variables() {
        let (config, _dir) = resolve_with(
            Some("[qemu]\nimage = \"$IMG_ROOT/qnx.qcow2\"\n"),
            &[("IMG_ROOT", "/images")],
        );
        assert_eq!(config.qemu.image, Some(PathBuf::from("/images/qnx.qcow2")));
    }

    #[test]
    fn invalid_arch_is_reported_with_hint() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(paths.config_file(), "[qnx]\narch = \"arm64x\"\n").unwrap();

        let err = Config::resolve(&paths, &Overrides::default(), &env(&[])).unwrap_err();
        let text = format!("{err:#}");
        assert!(
            text.contains("unknown variant") || text.contains("aarch64"),
            "unhelpful error: {text}"
        );
    }

    #[test]
    fn unknown_key_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(dir.path());
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(paths.config_file(), "[qemu]\nmem = 4096\n").unwrap();
        let err = Config::resolve(&paths, &Overrides::default(), &env(&[])).unwrap_err();
        assert!(err.to_string().contains("invalid TOML"));
    }

    #[test]
    fn validation_flags_missing_path_and_bad_port() {
        let mut config = Config::default();
        config.qnx.sdp_root = Some(PathBuf::from("/definitely/not/here"));
        config.qemu.ssh_port = 22;
        config.qemu.memory_mb = 8;
        let report = config.validate();
        assert!(!report.is_ok());
        assert!(report.error_count() >= 3);
        assert!(report
            .issues
            .iter()
            .any(|i| i.setting == "qemu.ssh_port" && i.fix.contains("2222")));
    }

    #[test]
    fn validation_accepts_defaults_with_warning_only() {
        let report = Config::default().validate();
        assert!(report.is_ok(), "issues: {:?}", report.issues);
    }

    #[test]
    fn to_toml_round_trips() {
        let config = Config::default();
        let text = config.to_toml().unwrap();
        let parsed: ConfigFile = toml::from_str(&text).unwrap();
        assert_eq!(parsed.qemu.memory_mb, config.qemu.memory_mb);
        assert_eq!(parsed.qnx.arch, config.qnx.arch);
    }

    #[test]
    fn level_gets_more_verbose_but_stops_at_trace() {
        assert_eq!(Level::Warn.more_verbose(1), Level::Info);
        assert_eq!(Level::Warn.more_verbose(9), Level::Trace);
    }

    #[test]
    fn no_color_forces_no_colour() {
        let (config, _dir) =
            resolve_with(Some("[output]\ncolor = \"always\"\n"), &[("NO_COLOR", "1")]);
        assert_eq!(config.output.color, ColorChoice::Never);
    }

    #[test]
    fn colour_policy_resolution() {
        assert!(ColorChoice::Always.enabled(false, false));
        assert!(!ColorChoice::Always.enabled(true, true));
        assert!(!ColorChoice::Auto.enabled(false, false));
        assert!(ColorChoice::Auto.enabled(false, true));
        assert!(!ColorChoice::Never.enabled(false, true));
    }
}
