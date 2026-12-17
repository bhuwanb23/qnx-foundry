//! §12.0.4 drift guard: every `IT-…` ID cited in test sources must
//! appear in the registry, and every ID in the registry's
//! implemented sections (Part 1 + Part 2, down to the Future
//! section) must be cited by a test.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn scan_ids(text: &str, out: &mut BTreeSet<String>) {
    // Token scan for IT-<MODULE>-<NNN> (module may contain '-').
    for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        if let Some(rest) = token.strip_prefix("IT-") {
            let parts: Vec<&str> = rest.split('-').collect();
            if parts.len() >= 2
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
                && parts.last().unwrap().chars().all(|c| c.is_ascii_digit())
            {
                out.insert(token.to_string());
            }
        }
    }
}

fn collect_source_ids(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("read test dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_source_ids(&path, &mut *out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("read test source");
            scan_ids(&text, &mut *out);
        }
    }
}

#[test]
fn registry_matches_test_sources() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = manifest.join("../..");
    let registry_text = std::fs::read_to_string(
        workspace.join("docs/testing/integration-test-registry.md"),
    )
    .expect("read registry");

    let mut registry_ids = BTreeSet::new();
    scan_ids(&registry_text, &mut registry_ids);

    // Rows in the implemented sections (Part 1 + Part 2, bounded
    // by the Future heading) must be cited.
    let implemented_section = registry_text
        .split("## Part 1")
        .nth(1)
        .and_then(|s| s.split("## Future").next())
        .expect("registry implemented sections");
    let mut implemented_ids = BTreeSet::new();
    scan_ids(implemented_section, &mut implemented_ids);

    let mut source_ids = BTreeSet::new();
    collect_source_ids(&manifest.join("tests"), &mut source_ids);
    collect_source_ids(&workspace.join("crates/foundry-port/tests"), &mut source_ids);
    // This guard file cites the pattern itself; drop the meta token.
    source_ids.remove("IT-<MODULE>-<NNN>");

    let orphan_sources: Vec<&String> = source_ids.difference(&registry_ids).collect();
    assert!(
        orphan_sources.is_empty(),
        "test IDs missing from registry: {orphan_sources:?}"
    );
    let missing_tests: Vec<&String> = implemented_ids.difference(&source_ids).collect();
    assert!(
        missing_tests.is_empty(),
        "registry IDs with no test: {missing_tests:?}"
    );
    let _: PathBuf = fixtures_marker();
}

fn fixtures_marker() -> PathBuf {
    common::fixtures_dir()
}

/// Collect fixture files under `root` as `/`-joined relative paths.
fn collect_fixture_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("read fixture dir") {
        let path = entry.expect("fixture entry").path();
        if path.is_dir() {
            collect_fixture_files(&path, root, out);
        } else {
            let rel = path
                .strip_prefix(root)
                .expect("fixture path under root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.insert(rel);
        }
    }
}

/// IT-FIXTURE-001 (§12.11): every file under `tests/fixtures/`
/// matches its SHA-256 in `checksums.json` (computed over
/// LF-normalized bytes, so CRLF/LF checkouts hash identically),
/// and the manifest carries no stale entries. `checksums.json`
/// itself is the only unhashed file.
#[test]
fn fixture_checksums_match_manifest() {
    use sha2::Digest;

    let root = common::fixtures_dir();
    let manifest_text =
        std::fs::read_to_string(root.join("checksums.json")).expect("read checksums.json");
    let manifest: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&manifest_text).expect("checksums.json parses");

    let mut files = BTreeSet::new();
    collect_fixture_files(&root, &root, &mut files);
    files.remove("checksums.json");

    for rel in &files {
        let expected = manifest
            .get(rel)
            .unwrap_or_else(|| panic!("{rel} missing from checksums.json"));
        let bytes = std::fs::read(root.join(rel)).expect("read fixture");
        let normalized = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let actual = hex(&sha2::Sha256::digest(normalized.as_bytes()));
        assert_eq!(&actual, expected, "checksum drift for {rel}");
    }
    for key in manifest.keys() {
        assert!(files.contains(key), "stale checksums.json entry: {key}");
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
