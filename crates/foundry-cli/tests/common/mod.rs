//! §12.0 integration-test harness shared by every binary test module.
//!
//! [`FoundryEnv`] is the Arrange step of the spec's three-part model:
//! a fresh temp directory, fixture materialisation helpers, and a
//! pre-configured `assert_cmd::Command` whose environment points
//! `HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `QNX_HOST` and
//! `QNX_TARGET` inside the temp dir, so no test ever touches the
//! developer's real home, state, or SDP install (§12.0.1).
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// Per-test isolated environment.
pub struct FoundryEnv {
    root: TempDir,
}

impl FoundryEnv {
    pub fn new() -> Self {
        Self {
            root: TempDir::new().expect("temp dir"),
        }
    }

    /// Temp root holding home/state/QNX stubs for this test.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// Absolute path under the temp root.
    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    /// Create (and return) a directory under the temp root.
    pub fn subdir(&self, rel: &str) -> PathBuf {
        let dir = self.path(rel);
        std::fs::create_dir_all(&dir).expect("create subdir");
        dir
    }

    /// Write a text file under the temp root, creating parents.
    pub fn write(&self, rel: &str, contents: &str) -> PathBuf {
        let path = self.path(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&path, contents).expect("write file");
        path
    }

    /// Create an empty file under the temp root. On Unix it is made
    /// executable so it can stand in for a stub tool on `PATH`.
    pub fn touch(&self, rel: &str) -> PathBuf {
        let path = self.write(rel, "");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&path).expect("stat stub").permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).expect("chmod stub");
        }
        path
    }

    /// A `foundry` invocation hermetically rooted in this env.
    /// `FOUNDRY_MOCK_ENV` is removed unless a test sets it itself.
    pub fn command(&self) -> assert_cmd::Command {
        let mut cmd = assert_cmd::Command::cargo_bin("foundry").expect("foundry binary");
        cmd.current_dir(self.root());
        cmd.env("HOME", self.path("home"));
        cmd.env("USERPROFILE", self.path("home"));
        cmd.env("XDG_DATA_HOME", self.path("xdg-data"));
        cmd.env("XDG_CONFIG_HOME", self.path("xdg-config"));
        cmd.env("QNX_HOST", self.path("qnx-host"));
        cmd.env("QNX_TARGET", self.path("qnx-target"));
        // State (qemu instances, verdict caches) stays in the temp
        // root too — required for hermetic qemu/trace binary tests.
        cmd.env("FOUNDRY_STATE_DIR", self.path("state"));
        cmd.env_remove("FOUNDRY_MOCK_ENV");
        cmd
    }

    /// Copy a fixture file/dir (from `tests/fixtures/`) into the env.
    pub fn copy_fixture(&self, fixture_rel: &str, dest_rel: &str) -> PathBuf {
        let src = fixtures_dir().join(fixture_rel);
        assert!(src.exists(), "fixture missing: {}", src.display());
        let dst = self.path(dest_rel);
        copy_recursive(&src, &dst);
        dst
    }
}

impl Default for FoundryEnv {
    fn default() -> Self {
        Self::new()
    }
}

/// Repo-root fixture library (`tests/fixtures/`, §12.1).
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Absolute path of one fixture entry.
pub fn fixture_path(rel: &str) -> PathBuf {
    fixtures_dir().join(rel)
}

/// Locate a program on the host `PATH` (`.exe` honoured on Windows).
pub fn tool_on_path(program: &str) -> Option<PathBuf> {
    let exe = format!("{program}.exe");
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .filter_map(|dir| {
            let plain = dir.join(program);
            let with_exe = dir.join(&exe);
            if plain.is_file() {
                Some(plain)
            } else if with_exe.is_file() {
                Some(with_exe)
            } else {
                None
            }
        })
        .next()
}

/// Toolchain gate (§12.4/§12.7 pattern): when any named program is
/// absent, print the reason and return `false` so the test returns
/// early as an explicit skip instead of a spurious failure.
pub fn toolchain_or_skip(programs: &[&str]) -> bool {
    let missing: Vec<&str> = programs
        .iter()
        .filter(|p| tool_on_path(p).is_none())
        .copied()
        .collect();
    if missing.is_empty() {
        true
    } else {
        eprintln!(
            "SKIP: required tool(s) not on PATH: {} (online-only test, §12.0.3)",
            missing.join(", ")
        );
        false
    }
}

fn copy_recursive(src: &Path, dst: &Path) {
    if src.is_dir() {
        std::fs::create_dir_all(dst).expect("create dest dir");
        for entry in std::fs::read_dir(src).expect("read fixture dir") {
            let entry = entry.expect("fixture entry");
            copy_recursive(&entry.path(), &dst.join(entry.file_name()));
        }
    } else {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).expect("create dest parent");
        }
        std::fs::copy(src, dst).expect("copy fixture file");
    }
}

// ---------------------------------------------------------------------------
// Doctor mock-environment materializer (§12.2; shared with §12.10
// scenarios). Builds mock/<descriptor>.json + fake-sdp/ + fake-tools/
// + home/ inside a FoundryEnv; returns the descriptor path.
// ---------------------------------------------------------------------------

const MOCK_HEADERS: [&str; 4] = ["sys/neutrino.h", "sys/slog2.h", "hw/inout.h", "sys/iomsg.h"];
const MOCK_LIBS: [&str; 3] = ["libc.so", "libsocket.so", "libm.so"];

fn mock_exe(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

/// Which optional pieces the fake SDP/tools tree carries.
pub struct MockTreeOpts {
    binutils_objdump: bool,
    usemsg: bool,
    aarch64_target: bool,
    make: bool,
    qemu_aarch64: bool,
}

impl MockTreeOpts {
    pub fn full() -> Self {
        Self {
            binutils_objdump: true,
            usemsg: true,
            aarch64_target: true,
            make: true,
            qemu_aarch64: true,
        }
    }
    pub fn partial() -> Self {
        Self {
            binutils_objdump: false,
            usemsg: false,
            aarch64_target: false,
            make: false,
            qemu_aarch64: false,
        }
    }
}

/// Build mock/<descriptor>.json + fake-sdp/ + fake-tools/ + home/
/// inside the env; returns the descriptor path to hand the binary.
pub fn materialize_mock_env(env: &FoundryEnv, descriptor: &str, opts: &MockTreeOpts) -> PathBuf {
    let base = "mock";
    env.subdir(base);
    // Descriptor copy: {DESCRIPTOR_DIR} == mock/ from here on.
    let src = fixtures_dir().join("mock-env").join(descriptor);
    let json = std::fs::read_to_string(&src).expect("read descriptor fixture");
    env.write(&format!("{base}/mock.json"), &json);

    let bin = |tool: &str| format!("{base}/fake-sdp/host/usr/bin/{}", mock_exe(tool));
    for tool in ["qcc", "q++", "mkifs"] {
        env.touch(&bin(tool));
    }
    env.touch(&bin("ntox86_64-ar"));
    if opts.binutils_objdump {
        env.touch(&bin("ntox86_64-objdump"));
    }
    env.touch(&bin("ntoaarch64le-ar"));
    env.touch(&bin("ntoaarch64le-objdump"));
    if opts.usemsg {
        env.touch(&bin("usemsg"));
    }
    env.write(&format!("{base}/fake-sdp/version.info"), "8.0.1\n");

    for header in MOCK_HEADERS {
        env.touch(&format!("{base}/fake-sdp/target/usr/include/{header}"));
    }
    let archs: &[&str] = if opts.aarch64_target {
        &["x86_64", "aarch64le"]
    } else {
        &["x86_64"]
    };
    for arch in archs {
        for lib in MOCK_LIBS {
            env.touch(&format!("{base}/fake-sdp/target/{arch}/lib/{lib}"));
        }
    }

    let tool = |name: &str| format!("{base}/fake-tools/{}", mock_exe(name));
    for name in [
        "rustc",
        "cargo",
        "rustup",
        "ssh",
        "scp",
        "git",
        "cmake",
        "python3",
        "qemu-system-x86_64",
    ] {
        env.touch(&tool(name));
    }
    if opts.make {
        env.touch(&tool("make"));
    }
    if opts.qemu_aarch64 {
        env.touch(&tool("qemu-system-aarch64"));
    }
    env.touch(&format!("{base}/fake-tools/kvm-dev"));

    env.touch(&format!("{base}/home/.qnx/license/licenses/foundry.lic"));
    let img = env.write(&format!("{base}/home/qnx.img"), "");
    std::fs::File::create(&img)
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();

    env.path(&format!("{base}/mock.json"))
}

/// Minimal tree for Mock C: descriptor + empty home/tools only.
pub fn materialize_mock_not_ready(env: &FoundryEnv) -> PathBuf {
    let src = fixtures_dir().join("mock-env/mock-c-not-ready.json");
    let json = std::fs::read_to_string(&src).expect("read descriptor fixture");
    env.write("mock/mock.json", &json);
    env.subdir("mock/fake-tools");
    env.subdir("mock/home");
    env.path("mock/mock.json")
}
