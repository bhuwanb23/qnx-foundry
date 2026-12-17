#!/usr/bin/env python3
"""Phase 16 (§16.5) performance baseline harness.

Methodology (spec 16.5.1): each benchmark runs 5 times, the first
run is discarded as warm-up, and the median of the remaining 4 is
reported. Cold-cache drops (Linux `drop_caches`) are not available
on the Windows baseline host; runs are back-to-back on a warm
cache instead — documented in docs/PERFORMANCE.md.

Benchmarks:
  doctor            `foundry doctor --json --offline` (target < 5s)
  migrate-fixture   `foundry migrate tests/fixtures/qnx7-fixture`
  migrate-synth50k  synthesised 50,000-line tree   (target < 10s)
  migrate-libuv     the §16.1 libuv clone, real-world scale
  logs-fixture      Log B fixture (2,000 lines)
  logs-synth50k     synthesised 50,000-line log    (target < 2s)
  porter-<lib>      in-process detection+match+patch wall time via
                    the §16.1 validate_library harness (3 runs;
                    full SDP pipeline totals are runbook-gated)

Usage: python scripts/bench_perf.py --label before|after [--skip-porter]
Output: JSON results to stdout (redirect to a file to keep).
"""

import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEMP = Path(tempfile.gettempdir())
BENCH = TEMP / "forge16-bench"


def find_binary() -> Path:
    candidates: list[Path] = []
    td = os.environ.get("CARGO_TARGET_DIR")
    if td:
        candidates += [Path(td) / "debug" / "foundry.exe", Path(td) / "debug" / "foundry"]
    candidates += [ROOT / "target" / "debug" / "foundry.exe", ROOT / "target" / "debug" / "foundry"]
    for c in candidates:
        if c.is_file():
            return c
    raise SystemExit("foundry binary not found; run `cargo build -p foundry-cli` first")


def host_spec() -> dict:
    spec = {
        "platform": platform.platform(),
        "python": platform.python_version(),
        "logical_cpus": os.cpu_count(),
    }
    try:
        out = subprocess.run(
            [
                "powershell", "-NoProfile", "-Command",
                "$c = Get-CimInstance Win32_Processor | Select-Object -First 1; "
                "$m = Get-CimInstance Win32_ComputerSystem; "
                "@($c.Name, [math]::Round($m.TotalPhysicalMemory/1GB,1)) -join ' | '",
            ],
            capture_output=True, text=True, timeout=60,
        )
        spec["cpu_ram"] = out.stdout.strip()
    except Exception as exc:  # noqa: BLE001
        spec["cpu_ram"] = f"unavailable ({exc})"
    return spec


def time_cmd(cmd: list[str], runs: int = 5, env: dict | None = None) -> dict:
    times: list[float] = []
    code = None
    for _ in range(runs):
        t0 = time.perf_counter()
        r = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           timeout=1200, env=env)
        times.append(time.perf_counter() - t0)
        code = r.returncode
    rest = times[1:] if len(times) > 1 else times
    return {
        "runs_s": [round(t, 3) for t in times],
        "median_s": round(statistics.median(rest), 3),
        "exit": code,
    }


HIT_LINES = [
    "    int epfd = epoll_create1(0); (void)epfd;\n",
    "    InterruptAttach(5, handler, 0, 0); /* qnx */\n",
    "    rate = cycles_per_sec;\n",
    "#if __LIBC_MINOR__ <= 3\n#endif\n",
    "    ThreadCtl(_NTO_TCTL_RUNMASK, mask_1);\n",
    "    void *p = mmap(0, 4096, 0, MAP_NOSYNC, -1, 0); (void)p;\n",
    "    void *h = dlopen(\"libc.so.5\", 0); (void)h;\n",
    "    long n = sysconf(_SC_NPROCESSORS_ONLN); (void)n;\n",
]


def synth_migrate_tree(root: Path) -> Path:
    if root.is_dir():
        return root
    src = root / "src"
    src.mkdir(parents=True)
    benign = [
        "static int helper_{n}(int x) {{ return x * {n} + 1; }}\n",
        "int compute_{n}(int v) {{ return helper_{n}(v) - {n}; }}\n",
        "    total += compute_{n}(i);\n",
    ]
    for f in range(250):  # 250 files x 200 lines = 50,000 lines
        lines = [f"/* synthesised module {f} (Phase 16 bench) */\n", "#include <stdio.h>\n"]
        for i in range(198):
            if i % 89 == 0:
                lines.append(HIT_LINES[(f + i) % len(HIT_LINES)])
            else:
                lines.append(benign[i % len(benign)].format(n=(i % 50) + 1))
        (src / f"mod{f:03d}.c").write_text("".join(lines), encoding="utf-8")
    return root


def synth_log(path: Path, total: int = 50_000) -> Path:
    if path.is_file():
        return path
    comps = [("io-sock", 3), ("sshd", 7), ("app", 11)]
    burst = 1000
    lines: list[str] = []
    ms = 0
    for i in range(total - burst):
        comp, pid = comps[i % 3]
        sev = "E" if i % 997 == 0 else "N" if i % 7 == 0 else "I"
        lines.append(f"{ms} {comp}:{pid} {sev} request seq={i}")
        ms += (i % 5) + 1
    for j in range(burst):  # 1,000 errors inside ~2 s: one dominant-pattern burst
        lines.append(f"{ms} app:11 E worker-{j % 13} failed to open channel {j}")
        ms += 2
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def _rmtree(path: Path) -> None:
    """rmtree that copes with git's read-only object files."""

    def onexc(func, p, _exc):
        os.chmod(p, 0o700)
        func(p)

    shutil.rmtree(path, onexc=onexc)


def porter_bench(example_bin: Path, label_results: dict) -> None:
    check_root = TEMP / "forge16-check"
    env = dict(os.environ)
    env["HOME"] = str(Path.home())
    for lib in ("spdlog", "libuv"):
        repo = check_root / lib
        if not repo.is_dir():
            label_results[f"porter-{lib}"] = {"skipped": f"clone not found at {repo}"}
            continue
        times: list[float] = []
        for run in range(3):
            work = BENCH / f"porter-{lib}-r{run}"
            if work.exists():
                _rmtree(work)
            out = BENCH / f"porter-{lib}-r{run}.json"
            t0 = time.perf_counter()
            r = subprocess.run(
                [str(example_bin), str(repo), str(out), str(work)],
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                timeout=1200, env=env,
            )
            times.append(time.perf_counter() - t0)
            if r.returncode != 0:
                label_results[f"porter-{lib}"] = {"error": f"exit {r.returncode} on run {run}"}
                break
        else:
            label_results[f"porter-{lib}"] = {
                "runs_s": [round(t, 3) for t in times],
                "median_s": round(statistics.median(times[1:]), 3),
                "note": "detection+match+patch wall via validate_library harness (clone from local path included; qcc/QEMU stages SKIP)",
            }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--label", default="before")
    ap.add_argument("--skip-porter", action="store_true")
    args = ap.parse_args()

    exe = find_binary()
    BENCH.mkdir(parents=True, exist_ok=True)
    results: dict = {"host": host_spec(), "binary": str(exe), "label": args.label, "bench": {}}
    b = results["bench"]

    b["doctor"] = time_cmd([str(exe), "doctor", "--json", "--offline"])

    fixture = ROOT / "tests" / "fixtures" / "qnx7-fixture"
    if fixture.is_dir():
        b["migrate-fixture"] = time_cmd([str(exe), "migrate", str(fixture), "--format", "json"])

    synth = synth_migrate_tree(BENCH / "migrate50k")
    b["migrate-synth50k"] = time_cmd([str(exe), "migrate", str(synth), "--format", "json"])

    libuv = TEMP / "forge16-check" / "libuv"
    if libuv.is_dir():
        b["migrate-libuv"] = time_cmd([str(exe), "migrate", str(libuv), "--format", "json"])
    else:
        b["migrate-libuv"] = {"skipped": f"clone not found at {libuv}"}

    log_b = ROOT / "tests" / "fixtures" / "logs" / "B-degraded.log"
    if log_b.is_file():
        b["logs-fixture"] = time_cmd([str(exe), "analyze", "logs", str(log_b), "--format", "json"])

    synth_log_path = synth_log(BENCH / "synth50k.log")
    b["logs-synth50k"] = time_cmd([str(exe), "analyze", "logs", str(synth_log_path), "--format", "json"])

    if not args.skip_porter:
        example_bin = None
        for base in ([Path(os.environ["CARGO_TARGET_DIR"])] if os.environ.get("CARGO_TARGET_DIR") else []) + [ROOT / "target"]:
            for name in ("validate_library.exe", "validate_library"):
                cand = base / "debug" / "examples" / name
                if cand.is_file():
                    example_bin = cand
        if example_bin is None:
            env = dict(os.environ)
            env["HOME"] = str(Path.home())
            subprocess.run(
                ["cargo", "build", "-p", "foundry-port", "--example", "validate_library"],
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=1200, env=env,
            )
            for base in ([Path(os.environ["CARGO_TARGET_DIR"])] if os.environ.get("CARGO_TARGET_DIR") else []) + [ROOT / "target"]:
                for name in ("validate_library.exe", "validate_library"):
                    cand = base / "debug" / "examples" / name
                    if cand.is_file():
                        example_bin = cand
        if example_bin is not None:
            porter_bench(example_bin, b)
        else:
            b["porter"] = {"skipped": "validate_library example binary not built"}

    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
