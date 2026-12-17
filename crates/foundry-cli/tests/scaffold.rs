//! §12.3 `foundry scaffold` integration tests (IT-SCAFFOLD-001..006).
//!
//! Structural assertions on generated trees (spec §12.3.1): required
//! artifacts present, non-empty, with landmark strings proving the
//! right template ran. Deviations from spec text, verified against
//! the actual templates/CLI and recorded in the phase-12 audit:
//! there is no `--no-interactive` flag (both args present ⇒
//! non-interactive by construction); the resmgr template generates
//! a server-only `src/main.c` (no client file) and links CMake
//! targets `socket dispatch slog2` (not `-lresmgr -ldispatch -lio`);
//! the service template receives with `MsgReceive` + pulse-code
//! dispatch and its client connects via `name_open` (not
//! `ConnectAttach`/`MsgReceivePulse`); the wizard is TTY-gated, so
//! IT-SCAFFOLD-005 pins the non-interactive path instead.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::FoundryEnv;

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn present(path: &Path) {
    assert!(path.is_file(), "expected file {}", path.display());
    assert!(
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 0,
        "expected non-empty file {}",
        path.display()
    );
}

fn ordered(text: &str, markers: &[&str]) -> bool {
    let mut pos = 0;
    for marker in markers {
        match text[pos..].find(marker) {
            Some(off) => pos += off + marker.len(),
            None => return false,
        }
    }
    true
}

fn file_set(root: &Path) -> BTreeSet<PathBuf> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeSet<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                out.insert(path.strip_prefix(base).unwrap().to_path_buf());
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

fn scaffold(env: &FoundryEnv, args: &[&str]) -> assert_cmd::assert::Assert {
    let mut full: Vec<&str> = vec!["scaffold"];
    full.extend(args);
    env.command().args(full).assert().success()
}

/// IT-SCAFFOLD-001 (`app` template).
#[test]
fn scaffold_app_structure() {
    let env = FoundryEnv::new();
    scaffold(&env, &["app", "test-app", "--no-git", "--with-signals"]);
    let root = env.path("test-app");
    let cmake = read(&root.join("CMakeLists.txt"));
    assert!(cmake.contains("qcc") && cmake.contains("QNX"), "QNX CMakeLists");
    let main = read(&root.join("src/main.c"));
    present(&root.join("src/main.c"));
    assert!(main.contains("slog2_register"), "slogger2 integration landmark");
    assert!(main.contains("sigaction"), "signal handler setup landmark");
    let readme = read(&root.join("README.md"));
    assert!(readme.contains("test-app"), "README names the project");
}

/// IT-SCAFFOLD-002 (`resmgr` template): five init landmarks in order.
#[test]
fn scaffold_resmgr_structure() {
    let env = FoundryEnv::new();
    scaffold(&env, &["resmgr", "test-resmgr", "--no-git"]);
    let root = env.path("test-resmgr");
    let server = read(&root.join("src/main.c"));
    present(&root.join("src/main.c"));
    assert!(
        ordered(
            &server,
            &[
                "dispatch_create",
                "iofunc_attr_init",
                "resmgr_attach",
                "dispatch_context_alloc",
                "dispatch_block",
                "dispatch_handler",
            ]
        ),
        "resmgr layers in scaffold order"
    );
    let cmake = read(&root.join("CMakeLists.txt"));
    let link_line = cmake
        .lines()
        .find(|l| l.contains("target_link_libraries"))
        .expect("link line");
    assert!(
        link_line.contains("dispatch") && link_line.contains("slog2"),
        "links dispatch+slog2 (actual template targets): {link_line}"
    );
}

/// IT-SCAFFOLD-003 (`service` template): pulse server + client.
#[test]
fn scaffold_service_structure() {
    let env = FoundryEnv::new();
    scaffold(&env, &["service", "test-service", "--no-git"]);
    let root = env.path("test-service");
    let server = read(&root.join("src/main.c"));
    present(&root.join("src/main.c"));
    assert!(server.contains("ChannelCreate"), "server channel");
    assert!(server.contains("MsgReceive"), "server receive loop");
    assert!(
        server.to_lowercase().contains("pulse"),
        "server pulse dispatch block"
    );
    let client = read(&root.join("client/main.c"));
    present(&root.join("client/main.c"));
    assert!(client.contains("name_open"), "client connect via name_open");
    assert!(client.contains("MsgSendPulse"), "client pulse send");
    let cmake = read(&root.join("CMakeLists.txt"));
    assert!(cmake.contains("add_executable(test_service "), "server binary declared");
    assert!(
        cmake.contains("add_executable(test_service_client"),
        "client binary declared"
    );
}

/// IT-SCAFFOLD-004 (`port` template): toolchain + porting notes.
#[test]
fn scaffold_port_structure() {
    let env = FoundryEnv::new();
    scaffold(&env, &["port", "test-port", "--no-git"]);
    let root = env.path("test-port");
    let toolchain_path = root.join("cmake/toolchain-qnx.cmake");
    present(&toolchain_path);
    let toolchain = read(&toolchain_path);
    assert!(toolchain.contains("QNX_HOST"), "toolchain expands QNX_HOST");
    assert!(toolchain.contains("CMAKE_SYSTEM_NAME"), "names the QNX system");
    let notes = read(&root.join("PORTING.md"));
    present(&root.join("PORTING.md"));
    assert!(notes.contains("libqnxcompat"), "shim guidance section");
    for linuxism in ["epoll", "pthread", "socket"] {
        assert!(notes.contains(linuxism), "porting notes cover {linuxism}");
    }
}

/// IT-SCAFFOLD-005: interactive wizard is TTY-gated; under pipes the
/// bare command must fail cleanly, and the both-args path the wizard
/// resolves to must produce the same tree shape. (Real-TTY wizard
/// behaviour: NOT VERIFIED headlessly — see audit.)
#[test]
fn scaffold_wizard_gated_off_tty() {
    let env = FoundryEnv::new();
    let output = env.command().arg("scaffold").output().expect("run scaffold");
    assert!(!output.status.success(), "bare scaffold errors without a TTY");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(combined.contains("missing template"), "clear guidance: {combined}");

    scaffold(&env, &["resmgr", "wizard-test", "--no-git"]);
    let root = env.path("wizard-test");
    present(&root.join("src/main.c"));
    present(&root.join("CMakeLists.txt"));
}

/// IT-SCAFFOLD-006: second run over an existing tree errors and
/// leaves the original tree untouched (no partial overwrite).
#[test]
fn scaffold_collision_leaves_tree_untouched() {
    let env = FoundryEnv::new();
    scaffold(&env, &["app", "collision-test", "--no-git"]);
    let root = env.path("collision-test");
    let before_files = file_set(&root);
    let before_main = read(&root.join("src/main.c"));

    let output = env
        .command()
        .args(["scaffold", "app", "collision-test", "--no-git"])
        .output()
        .expect("second run");
    assert!(!output.status.success(), "collision must fail");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("already exists"),
        "clear collision message: {combined}"
    );
    assert_eq!(file_set(&root), before_files, "tree untouched");
    assert_eq!(read(&root.join("src/main.c")), before_main, "content untouched");
}
