#!/usr/bin/env python3
"""Generate the living parts of the QNX Foundry documentation.

Spec section 13.0.2: three parts of the docs are generated, never
hand-maintained:

  * the command reference in README.md  (from `foundry ... --help`)
  * the rules summary + coverage matrix in docs/RULES.md
    (from crates/foundry-port/src/rules.rs, tests/fixtures/fixture-manifest.md,
     and docs/testing/integration-test-registry.md)
  * the configuration key table in docs/ARCHITECTURE.md
    (from crates/foundry-core/src/config/mod.rs)

Generated regions are delimited by:

    <!-- GENERATED:BEGIN <name> -->
    ...
    <!-- GENERATED:END <name> -->

Run `python3 scripts/generate-docs.py` to (re)write them, or with
`--check` to fail (exit 1) when any region is stale. CI runs --check.

Binary discovery: --binary <path>, else $FOUNDRY_BIN, else
$CARGO_TARGET_DIR/debug/foundry(.exe), else ./target/debug/foundry(.exe).
Build first:  cargo build -p foundry-cli
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# --------------------------------------------------------------------------
# Curated per-command metadata. Flag *existence* and descriptions are
# validated/generated from --help; purposes, exit codes, and examples are
# human-curated contracts that --help cannot express.
# --------------------------------------------------------------------------

GLOBAL_FLAGS = {"--json", "--quiet", "--config", "--verbose", "--arch", "--help"}

# command key -> metadata. Key is the subcommand path, space separated.
COMMANDS: dict[str, dict] = {
    "config": {
        "purpose": "Read, write, and check the QNX Foundry configuration file.",
        "key_flags": [],
        "exit_codes": [("0", "Success"), ("1", "Error (including invalid configuration)")],
        "example": "foundry config show",
        "parent": True,
    },
    "config init": {
        "purpose": "Write a commented configuration file with all defaults to the config path.",
        "key_flags": ["--force"],
        "exit_codes": [("0", "Config file written"), ("1", "Error (e.g. file exists without --force)")],
        "example": "foundry config init",
    },
    "config show": {
        "purpose": "Print the fully resolved configuration (defaults, file, environment, flags).",
        "key_flags": [],
        "exit_codes": [("0", "Success"), ("1", "Error")],
        "example": "foundry config show --json",
    },
    "config validate": {
        "purpose": "Check configured paths and value ranges; exit 1 on any error.",
        "key_flags": [],
        "exit_codes": [("0", "Configuration is valid"), ("1", "Validation errors found")],
        "example": "foundry config validate",
    },
    "doctor": {
        "purpose": (
            "Run 39 environment checks (host, SDP, qcc, QEMU, licences) in 9 groups "
            "and report a READY / PARTIAL / NOT_READY verdict."
        ),
        "key_flags": ["--offline", "--fix", "--yes"],
        "exit_codes": [
            ("0", "READY — every required check passed"),
            ("1", "PARTIAL — some checks failed or warned"),
            ("2", "NOT_READY — required checks failed (also the CLI usage-error code)"),
        ],
        "example": "foundry doctor --offline",
    },
    "scaffold": {
        "purpose": (
            "Generate a complete QNX 8.0 project (app, resmgr, service, or port) "
            "from a built-in template, matching your SDP layout."
        ),
        "key_flags": [
            "--output", "--build-system", "--no-git", "--no-readme", "--build-test",
            "--with-slogger2", "--without-slogger2", "--with-signals", "--with-args",
            "--with-attr", "--with-notify", "--with-timer", "--device-path",
            "--channel-name", "--source-url", "--upstream-build-system", "--author",
        ],
        "exit_codes": [
            ("0", "Project generated (--build-test reports its own outcome inline)"),
            ("1", "Error (bad template/name, output exists, environment problems)"),
        ],
        "example": "foundry scaffold resmgr my-driver --with-attr --with-notify",
    },
    "port": {
        "purpose": (
            "Port a Linux C/C++ project to QNX 8.0: clone, detect the build system, "
            "build with qcc, match errors against the 37-rule database, patch or shim, "
            "rebuild to convergence, and emit a report plus a git patch set."
        ),
        "key_flags": [
            "--fix-strategy", "--max-iterations", "--no-qemu", "--smoke-test",
            "--yes", "--full-clone", "--no-submodules",
        ],
        "exit_codes": [
            ("0", "Ported (build converges; optional QEMU smoke test passed)"),
            ("1", "Failure (pipeline or build error)"),
            ("2", "Invalid input (bad URL/path/options)"),
            ("3", "Stopped — partially ported (iteration limit, stall, or aborted)"),
        ],
        "example": "foundry port https://github.com/gabime/spdlog",
        "note": "Requires a QNX SDP 8.0 host (qcc). Without one, pre-flight fails cleanly.",
    },
    "migrate": {
        "purpose": (
            "Scan a QNX 7.x codebase for 8.0 migration issues: 59 patterns across "
            "10 categories, with an effort score, `--watch` session deltas, and a checklist."
        ),
        "key_flags": [
            "--ci", "--format", "--output", "--severity", "--category",
            "--fix-hints", "--checklist", "--watch", "--include-comments",
        ],
        "exit_codes": [
            ("0", "Scan completed (any mode); with `--ci`: no findings"),
            ("1", "With `--ci`: warnings only, no breaking findings"),
            ("2", "With `--ci`: BREAKING findings present (dry-run usage errors also exit 2)"),
            ("3", "With `--ci`: scanner error"),
        ],
        "example": "foundry migrate ./legacy-qnx7 --ci",
    },
    "analyze": {
        "purpose": "Lint QNX buildfiles and analyze slog2 logs for errors, unsafe capabilities, and anomalies.",
        "key_flags": [],
        "exit_codes": [("0", "Success"), ("2", "CLI usage error")],
        "example": "foundry analyze buildfile demo/foundry-demo.buildfile --ci",
        "parent": True,
    },
    "analyze buildfile": {
        "purpose": (
            "Lint a QNX .buildfile: missing/unsafe capabilities, service ordering, "
            "keyword and structure rules Gated by the services profile."
        ),
        "key_flags": [
            "--ci", "--format", "--output", "--severity", "--rule",
            "--fix-hints", "--services-profile", "--capabilities-db",
        ],
        "exit_codes": [
            ("0", "Report rendered; with `--ci`: no ERROR findings"),
            ("1", "With `--ci`: ERROR findings present"),
            ("2", "Parser failure or unreadable buildfile"),
        ],
        "example": "foundry analyze buildfile demo/foundry-demo.buildfile --ci",
    },
    "analyze logs": {
        "purpose": (
            "Analyze a slog2 session log: verdict (HEALTHY/DEGRADED/CRITICAL), "
            "dominant sources, burst and trend detection, timeline buckets."
        ),
        "key_flags": ["--ci", "--format", "--output"],
        "exit_codes": [
            ("0", "HEALTHY"),
            ("1", "DEGRADED"),
            ("2", "CRITICAL"),
            ("3", "Parse failure"),
        ],
        "example": "foundry analyze logs session.log --ci",
    },
    "qemu": {
        "purpose": "Manage QEMU instances running QNX 8.0 images: boot, deploy, test, shell, status, stop.",
        "key_flags": [],
        "exit_codes": [("0", "Success"), ("1", "Error"), ("2", "CLI usage error")],
        "example": "foundry qemu boot demo --image ~/images/qnx800.qcow2 --dry-run",
        "parent": True,
    },
    "qemu boot": {
        "purpose": (
            "Boot a QNX image under QEMU: detect architecture from the image, "
            "allocate free SSH/QMP ports, wait for SSH readiness, record instance state."
        ),
        "key_flags": [
            "--image", "--dry-run", "--memory", "--timeout", "--arch",
            "--detach", "--no-kvm", "--qemu-flag", "--bios",
        ],
        "exit_codes": [
            ("0", "Instance booted (or command line printed for --dry-run)"),
            ("1", "Error (no image configured, QEMU missing, boot/SSH timeout)"),
            ("2", "Dry-run without an image (`--image` unset and no config default)"),
        ],
        "example": "foundry qemu boot demo --image ~/images/qnx800.qcow2 --dry-run",
    },
    "qemu deploy": {
        "purpose": "Copy a host binary into a running instance over SCP (instance name is positional).",
        "key_flags": [],
        "exit_codes": [("0", "Deployed"), ("1", "Error (instance not running, transfer failed)")],
        "example": "foundry qemu deploy demo ./build/hello",
    },
    "qemu test": {
        "purpose": "Deploy a binary to a running instance, execute it on the guest, and report PASS/FAIL.",
        "key_flags": [
            "--args", "--dest", "--timeout", "--env", "--no-deploy",
            "--capture-output", "--pass-on-exit", "--format", "--user", "--key",
        ],
        "exit_codes": [
            ("0", "PASS — guest exit code accepted"),
            ("1", "FAIL — guest exited non-zero or timed out"),
            ("2", "Deploy error"),
            ("3", "Connect error"),
        ],
        "example": "foundry qemu test demo ./build/hello",
    },
    "qemu shell": {
        "purpose": "Open an interactive SSH shell inside a running instance.",
        "key_flags": [],
        "exit_codes": [("0", "Shell session ended"), ("1", "Error (instance not running)")],
        "example": "foundry qemu shell demo",
    },
    "qemu status": {
        "purpose": "Report instance state (READY/STOPPED, pid, ports); stale state with a dead pid is recovered to STOPPED.",
        "key_flags": [],
        "exit_codes": [("0", "Success")],
        "example": "foundry qemu status",
    },
    "qemu stop": {
        "purpose": "Stop an instance gracefully (QMP powerdown, then SIGTERM/SIGKILL escalation), updating its state file.",
        "key_flags": [],
        "exit_codes": [("0", "Stopped"), ("1", "Error (instance not running)")],
        "example": "foundry qemu stop demo",
    },
    "trace": {
        "purpose": "Capture QNX kernel traces from a guest and analyze .kev files on the host via traceprinter.",
        "key_flags": [],
        "exit_codes": [("0", "Success"), ("1", "Error"), ("2", "CLI usage error")],
        "example": "foundry trace summary trace.kev",
        "parent": True,
    },
    "trace capture": {
        "purpose": "Start tracelogger on a running instance for a bounded duration and retrieve the .kev file to the host.",
        "key_flags": [
            "--duration", "--events", "--host", "--output-dir",
            "--remote-path", "--no-retrieve", "--format",
        ],
        "exit_codes": [
            ("0", "Trace captured (and retrieved unless --no-retrieve)"),
            ("1", "Error (instance not running, capture/retrieve failed)"),
        ],
        "example": "foundry trace capture demo --duration 10",
    },
    "trace summary": {
        "purpose": "Summarize a .kev file: event counts by class/type, dominant events, time buckets.",
        "key_flags": ["--format", "--traceprinter-path"],
        "exit_codes": [
            ("0", "Summary rendered"),
            ("1", "traceprinter not found on the host"),
            ("2", ".kev file missing or unreadable"),
        ],
        "example": "foundry trace summary trace.kev",
    },
    "trace check": {
        "purpose": "Run anomaly checks TC-001..TC-006 over a .kev file and report a NORMAL/WARNING/ANOMALY verdict.",
        "key_flags": ["--ci", "--format", "--traceprinter-path"],
        "exit_codes": [
            ("0", "NORMAL"),
            ("1", "WARNING findings"),
            ("2", "ANOMALY findings"),
            ("3", "Parse failure, missing .kev, or traceprinter not found"),
        ],
        "example": "foundry trace check trace.kev --ci",
    },
    "dashboard": {
        "purpose": (
            "Live full-screen terminal dashboard: doctor verdict, QEMU instances, "
            "port job, and build results, refreshed by background pollers."
        ),
        "key_flags": ["--refresh-ms", "--theme", "--instance", "--port-job", "--no-doctor", "--log"],
        "exit_codes": [
            ("0", "Clean quit (q / Esc)"),
            ("1", "No interactive terminal available"),
            ("2", "Invalid flag value (validated before the TTY check)"),
        ],
        "example": "foundry dashboard --refresh-ms 1000",
        "note": "Requires an interactive terminal (minimum 80x24). The global --json flag does not apply.",
    },
}

CATEGORY_DISPLAY = {
    "Linker": "Linker",
    "Header": "Header",
    "Api": "API",
    "Sockopt": "Socket option",
    "Define": "Define",
    "BuildSystem": "Build system",
}


# --------------------------------------------------------------------------
# Binary + --help parsing
# --------------------------------------------------------------------------

def find_binary(explicit: str | None) -> Path:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    if os.environ.get("FOUNDRY_BIN"):
        candidates.append(Path(os.environ["FOUNDRY_BIN"]))
    exe = "foundry.exe" if os.name == "nt" else "foundry"
    target_dir = os.environ.get("CARGO_TARGET_DIR")
    if target_dir:
        candidates.append(Path(target_dir) / "debug" / exe)
    candidates.append(ROOT / "target" / "debug" / exe)
    for cand in candidates:
        if cand.exists():
            return cand
    raise SystemExit(
        "foundry binary not found; build it first (`cargo build -p foundry-cli`) "
        "or pass --binary <path>. Tried: " + ", ".join(str(c) for c in candidates)
    )


def run_help(binary: Path, args: list[str]) -> str:
    proc = subprocess.run(
        [str(binary), *args, "--help"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    return proc.stdout + proc.stderr


OPTION_RE = re.compile(r"^(\s{2,})(-\w,\s+)?(--[a-z][a-z0-9-]*)([^\n]*)$")


def parse_help(text: str) -> dict:
    """Return {'usage': str, 'subcommands': [...], 'options': {flag: desc}}."""
    lines = text.splitlines()
    usage = ""
    subcommands: list[str] = []
    options: dict[str, str] = {}
    section = ""
    current_flag: str | None = None
    current_desc: list[str] = []

    def flush() -> None:
        nonlocal current_flag, current_desc
        if current_flag:
            desc = " ".join(" ".join(current_desc).split())
            options.setdefault(current_flag, desc)
        current_flag, current_desc = None, []

    for i, line in enumerate(lines):
        if line.startswith("Usage:"):
            usage = line[len("Usage:"):].strip()
            # clap may wrap the usage line; keep consuming indented continuations.
            j = i + 1
            while j < len(lines) and lines[j].startswith(" ") and not lines[j].strip() == "":
                if OPTION_RE.match(lines[j]) or re.match(r"^\s{2,}[A-Z][a-z]+:", lines[j]):
                    break
                usage += " " + lines[j].strip()
                j += 1
        if re.match(r"^[A-Z][A-Za-z]+:$", line):
            flush()
            section = line.rstrip(":")
            continue
        m = OPTION_RE.match(line)
        if section == "Options" and m:
            flush()
            current_flag = m.group(3)
            rest = m.group(4).strip()
            # Same-line description is separated by 2+ spaces.
            parts = re.split(r"\s{2,}", rest, maxsplit=1)
            if len(parts) == 2 and parts[1]:
                current_desc = [parts[1]]
            continue
        if section == "Options" and current_flag and line.strip():
            indent = len(line) - len(line.lstrip())
            if indent >= 6:
                current_desc.append(line.strip())
            continue
        if section == "Commands":
            m2 = re.match(r"^\s{2}(\S+)\s", line)
            if m2:
                subcommands.append(m2.group(1))
    flush()
    return {"usage": usage, "subcommands": subcommands, "options": options}


def md_escape(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ")


# --------------------------------------------------------------------------
# Block builders
# --------------------------------------------------------------------------

def command_reference(binary: Path) -> str:
    out: list[str] = []
    out.append(
        "Generated from the binary's own `--help` output by "
        "`scripts/generate-docs.py` — flag descriptions are parsed, purposes and "
        "exit-code contracts are curated. Every command also accepts the global "
        "flags `--json`, `--quiet`, `--config <PATH>`, `-v/--verbose`, and "
        "`--arch <ARCH>` where applicable; CLI usage errors exit `2`."
    )
    problems: list[str] = []
    for key, meta in COMMANDS.items():
        args = key.split()
        parsed = parse_help(run_help(binary, args))
        usage = re.sub(r"\bfoundry(\.exe)?\b", "foundry", parsed["usage"]).strip()
        out.append("")
        out.append(f"### `foundry {key}`")
        out.append("")
        out.append(meta["purpose"])
        out.append("")
        out.append("**Syntax**")
        out.append("")
        out.append("```bash")
        out.append(usage or f"foundry {key} [OPTIONS]")
        out.append("```")
        if meta.get("parent"):
            subs = [s for s in parsed["subcommands"] if s != "help"]
            if subs:
                out.append("")
                out.append("Subcommands: " + ", ".join(f"`{s}`" for s in subs) + ".")
        # The curated key_flags list is a validation subset (it must exist
        # in --help); the rendered table is the complete parsed flag set.
        for flag in meta["key_flags"]:
            if flag not in parsed["options"]:
                problems.append(f"{key}: curated flag {flag} not in --help")
        rows = [
            (f, d) for f, d in parsed["options"].items()
            if f not in GLOBAL_FLAGS
        ]
        if rows:
            out.append("")
            out.append("**Flags**")
            out.append("")
            out.append("| Flag | Description |")
            out.append("|---|---|")
            for flag, desc in rows:
                out.append(f"| `{flag}` | {md_escape(desc)} |")
        out.append("")
        out.append("**Exit codes**")
        out.append("")
        out.append("| Code | Meaning |")
        out.append("|---|---|")
        for code, meaning in meta["exit_codes"]:
            out.append(f"| `{code}` | {meaning} |")
        out.append("")
        out.append("**Example**")
        out.append("")
        out.append("```bash")
        out.append(meta["example"])
        out.append("```")
        if meta.get("note"):
            out.append("")
            out.append(f"> [!NOTE]\n> {meta['note']}")
    if problems:
        raise SystemExit("command reference problems:\n" + "\n".join(problems))
    return "\n".join(out) + "\n"


def parse_rules() -> list[dict]:
    src = (ROOT / "crates" / "foundry-port" / "src" / "rules.rs").read_text(encoding="utf-8")
    start = src.index("pub fn all_rules")
    body = src[start:]
    anchors = list(re.finditer(r"\bid:\s*(\d+),", body))
    rules: list[dict] = []
    for idx, anchor in enumerate(anchors):
        end = anchors[idx + 1].start() if idx + 1 < len(anchors) else len(body)
        window = body[anchor.start():end]

        def grab(pattern: str) -> str:
            m = re.search(pattern, window)
            return m.group(1) if m else ""

        shim = grab(r"\bshim:\s*(Some|None)")
        rules.append({
            "id": int(anchor.group(1)),
            "name": grab(r'\bname:\s*"([^"]+)"'),
            "description": grab(r'\bdescription:\s*"([^"]+)"'),
            "category": grab(r"\bcategory:\s*(\w+)"),
            "confidence": grab(r"\bconfidence:\s*(\w+)"),
            "upstream": grab(r"\bupstream_friendly:\s*(true|false)"),
            "strategy": "patch + shim" if shim == "Some" else "patch",
        })
    rules.sort(key=lambda r: r["id"])
    return rules


def rules_summary() -> str:
    rules = parse_rules()
    if len(rules) != 37:
        raise SystemExit(f"expected 37 rules in rules.rs, parsed {len(rules)}")
    out = [
        "Generated from `all_rules()` in `crates/foundry-port/src/rules.rs` "
        "by `scripts/generate-docs.py`. Rule DB version: `1.0.0` "
        "(`RULE_DB_VERSION`). IDs are the integer database IDs; the "
        "`QNX-PORT-NNN` spelling is a zero-padded display label.",
        "",
        "| Rule | Name | Category | Confidence | Strategy | Upstream-safe |",
        "|---|---|---|---|---|---|",
    ]
    for r in rules:
        out.append(
            f"| `QNX-PORT-{r['id']:03d}` | {md_escape(r['name'])} "
            f"| {CATEGORY_DISPLAY.get(r['category'], r['category'])} "
            f"| {r['confidence']} | {r['strategy']} "
            f"| {'yes' if r['upstream'] == 'true' else 'no'} |"
        )
    return "\n".join(out) + "\n"


def rules_coverage() -> str:
    manifest = (ROOT / "tests" / "fixtures" / "fixture-manifest.md").read_text(encoding="utf-8")
    registry = (ROOT / "docs" / "testing" / "integration-test-registry.md").read_text(encoding="utf-8")
    for it_id in ("IT-PORT-001", "IT-PORT-002"):
        if it_id not in registry:
            raise SystemExit(f"{it_id} missing from the test registry")
    planted: dict[int, str] = {}
    for m in re.finditer(r"^\|\s*(\d+)\s*\|[^|]+\|\s*`([^`]+)`", manifest, re.M):
        planted[int(m.group(1))] = m.group(2)
    rules = parse_rules()
    missing = [r["id"] for r in rules if r["id"] not in planted]
    if missing:
        raise SystemExit(f"fixture manifest has no planted-at row for rules: {missing}")
    out = [
        "Generated from `tests/fixtures/fixture-manifest.md` (planted violations) "
        "and `docs/testing/integration-test-registry.md` by "
        "`scripts/generate-docs.py`. Every rule is exercised by the in-process "
        "matcher coverage test (`IT-PORT-001`, `crates/foundry-port/tests/port_coverage.rs`) "
        "and the per-rule landmark spot checks (`IT-PORT-002`).",
        "",
        "| Rule | Planted violation (fixture) | Exercised by | Status |",
        "|---|---|---|---|",
    ]
    for r in rules:
        out.append(
            f"| `QNX-PORT-{r['id']:03d}` | `{md_escape(planted[r['id']])}` "
            f"| IT-PORT-001, IT-PORT-002 | TESTED |"
        )
    return "\n".join(out) + "\n"


CONFIG_SECTIONS = {
    "QnxConfig": "qnx",
    "QemuConfig": "qemu",
    "SshConfig": "ssh",
    "PortConfig": "port",
    "OutputConfig": "output",
    "GitConfig": "git",
}


def brace_block(text: str, start: int) -> str:
    """Return the brace-balanced block starting at the first '{' >= start."""
    i = text.index("{", start)
    depth = 0
    for j in range(i, len(text)):
        if text[j] == "{":
            depth += 1
        elif text[j] == "}":
            depth -= 1
            if depth == 0:
                return text[i:j]
    raise ValueError("unbalanced braces")


def type_display(raw: str) -> str:
    raw = raw.strip()
    optional = False
    if raw.startswith("Option<") and raw.endswith(">"):
        optional = True
        raw = raw[len("Option<"):-1].strip()
    mapping = {
        "PathBuf": "path", "String": "string", "bool": "bool",
        "u32": "integer", "u16": "integer", "u64": "integer",
        "Vec<String>": "list of strings",
    }
    base = mapping.get(raw, raw)
    return f"{base} (optional)" if optional else base


def config_keys() -> str:
    src = (ROOT / "crates" / "foundry-core" / "src" / "config" / "mod.rs").read_text(encoding="utf-8")
    out = [
        "Generated from the `*Config` structs in `crates/foundry-core/src/config/mod.rs` "
        "by `scripts/generate-docs.py`. Keys are TOML paths; precedence is "
        "defaults < file < environment < CLI flags.",
        "",
        "| Key | Type | Default |",
        "|---|---|---|",
    ]
    for struct, section in CONFIG_SECTIONS.items():
        body = brace_block(src, src.index(f"pub struct {struct}"))
        fields = re.findall(r"pub\s+(\w+):\s*([^,\n]+),", body)
        defaults: dict[str, str] = {}
        impl_at = src.find(f"impl Default for {struct}")
        if impl_at != -1:
            dbody = brace_block(src, impl_at)
            for fm in re.finditer(r"\b(\w+):\s*([^,\n]+),", dbody):
                defaults[fm.group(1)] = fm.group(2).strip()
        for fname, ftype in fields:
            default = defaults.get(fname, "—")
            out.append(
                f"| `{section}.{fname}` | {type_display(ftype)} | `{md_escape(default)}` |"
            )
        out.append("")
    return "\n".join(out).rstrip() + "\n"


# --------------------------------------------------------------------------
# Marker application
# --------------------------------------------------------------------------

TARGETS: dict[str, str] = {
    "command-reference": "README.md",
    "rules-summary": "docs/RULES.md",
    "rules-coverage": "docs/RULES.md",
    "config-keys": "docs/ARCHITECTURE.md",
}

MARKER_RE = re.compile(
    r"(<!-- GENERATED:BEGIN (\S+) -->)(.*?)(<!-- GENERATED:END \2 -->)", re.S
)


def build_blocks(binary: Path) -> dict[str, str]:
    return {
        "command-reference": command_reference(binary),
        "rules-summary": rules_summary(),
        "rules-coverage": rules_coverage(),
        "config-keys": config_keys(),
    }


def apply_blocks(blocks: dict[str, str], check: bool) -> int:
    stale: list[str] = []
    by_file: dict[str, list[tuple[str, str]]] = {}
    for name, rel in TARGETS.items():
        by_file.setdefault(rel, []).append((name, blocks[name]))
    for rel, items in by_file.items():
        path = ROOT / rel
        if not path.exists():
            print(f"SKIP {rel}: file does not exist yet")
            continue
        text = path.read_text(encoding="utf-8")
        new_text = text
        for name, content in items:
            m = re.search(
                r"(<!-- GENERATED:BEGIN " + re.escape(name) + r" -->)(.*?)"
                r"(<!-- GENERATED:END " + re.escape(name) + r" -->)",
                new_text, re.S,
            )
            if not m:
                print(f"SKIP {name}: no markers in {rel}")
                continue
            replacement = m.group(1) + "\n" + content + m.group(3)
            if m.group(0) != replacement:
                stale.append(f"{rel}: {name}")
            new_text = new_text[:m.start()] + replacement + new_text[m.end():]
        if check:
            continue
        if new_text != text:
            path.write_text(new_text, encoding="utf-8", newline="\n")
            print(f"updated {rel}")
    if check:
        if stale:
            print("STALE generated blocks:")
            for entry in stale:
                print(f"  {entry}")
            print("Run: python3 scripts/generate-docs.py")
            return 1
        print("generated blocks up to date")
        return 0
    return 0


def main() -> int:
    args = sys.argv[1:]
    check = "--check" in args
    binary_arg = None
    if "--binary" in args:
        binary_arg = args[args.index("--binary") + 1]
    binary = find_binary(binary_arg)
    blocks = build_blocks(binary)
    return apply_blocks(blocks, check)


if __name__ == "__main__":
    raise SystemExit(main())
