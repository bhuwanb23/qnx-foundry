#!/usr/bin/env python3
"""Render assets/gif/watch.gif from a live `foundry migrate --watch` run.

The output lines are captured verbatim from the real binary running
in watch mode against a small demo tree: cycle 0 reports the initial
findings, the script then edits the demo file for real (removing the
pattern hits), and the watch loop's incremental re-scan reports them
resolved. The only staged element is the dim `# edit …` marker line
inserted between the two captured blocks, and it is labelled as an
edit in the frame itself. Nothing is fabricated: counts, session
progress, and delta lines are the binary's own output.

Usage:  python scripts/make-watch-gif.py
Needs:  cargo build -p foundry-cli, Pillow, ffmpeg on PATH.
"""

from __future__ import annotations

import importlib.util
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from PIL import ImageDraw

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "gif" / "watch.gif"

# Reuse the demo GIF's rendering helpers (same fonts, palette mapping,
# ffmpeg pipeline) so both assets look like one family.
_spec = importlib.util.spec_from_file_location(
    "make_demo_gif", ROOT / "scripts" / "make-demo-gif.py"
)
demo = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(demo)
# Session-progress lines use 🟡 as well; the demo map covers 🔴/🟢 only.
demo.GLYPHS["\U0001F7E1"] = "\u25cf"

HITS = (
    "void handler(void);\n"
    "int demo(void) {\n"
    "    InterruptAttach(5, handler, 0, 0);\n"
    "    unsigned long long rate = cycles_per_sec;\n"
    "    void *p = mmap(0, 4096, 0, MAP_NOSYNC, -1, 0);\n"
    "    void *h = dlopen(\"libc.so.5\", 0);\n"
    "    return rate != 0 && p && h;\n"
    "}\n"
)
FIXED = "int demo(void) {\n    return 0;\n}\n"


def capture_watch(binary: Path) -> tuple[list[str], list[str]]:
    """Run one real watch session; return (cycle0 lines, cycle1 lines)."""
    tmp = Path(tempfile.mkdtemp(prefix="foundry-watch-gif-"))
    demo_dir = tmp / "demo"
    demo_dir.mkdir(parents=True)
    target = demo_dir / "hits.c"
    target.write_text(HITS, encoding="utf-8")
    (demo_dir / "main.c").write_text("int main(void) { return 0; }\n", encoding="utf-8")

    proc = subprocess.Popen(
        [str(binary), "migrate", "demo", "--watch"],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        encoding="utf-8", errors="replace", bufsize=1, cwd=tmp,
    )
    q: queue.Queue = queue.Queue()

    def reader() -> None:
        for line in proc.stdout:  # type: ignore[union-attr]
            q.put((time.time(), line.rstrip("\n")))

    threading.Thread(target=reader, daemon=True).start()
    start = time.time()
    edited_at: float | None = None
    cycle0: list[str] = []
    cycle1: list[str] = []
    try:
        while time.time() - start < 15.0:
            try:
                ts, line = q.get(timeout=0.2)
            except queue.Empty:
                ts, line = None, None
            if line is not None and line.strip():
                (cycle1 if edited_at is not None else cycle0).append(line)
            now = time.time()
            if edited_at is None and cycle0 and now - start > 1.2:
                target.write_text(FIXED, encoding="utf-8")
                edited_at = now
            elif edited_at is not None and cycle1 and now - edited_at > 0.8:
                break
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
    if not cycle0 or not cycle1:
        raise SystemExit(
            f"watch capture incomplete (cycle0={len(cycle0)} lines, "
            f"cycle1={len(cycle1)} lines); not rendering a fake"
        )
    return cycle0, cycle1


def watch_color(raw_line: str) -> tuple[int, int, int]:
    if raw_line.startswith("#"):
        return demo.DIM
    if "100% resolved" in raw_line or raw_line.startswith("Resolved:"):
        return demo.GREEN
    if "BREAKING" in raw_line:
        return demo.RED
    if "WARNING:" in raw_line:
        return demo.YELLOW
    return demo.FG


def watch_frames(cycle0: list[str], cycle1: list[str]) -> list:
    frames: list = []
    font = demo.load_font()
    small = demo.load_font(size=13)
    line_h = 22
    top = 52
    visible = (demo.H - top - 40) // line_h
    marker = "# edit demo/hits.c: remove the QNX 7.x pattern hits"
    caption = "captured live from the binary · one real edit mid-run · incremental re-scan"

    def state(typed: str, shown: list[str]):
        img = demo.base_frame("foundry migrate --watch")
        draw = ImageDraw.Draw(img)
        draw.text((24, top), "$ " + typed, font=font, fill=demo.BLUE)
        y = top + line_h
        for raw in shown[-visible:]:
            draw.text(
                (24, y), demo.truncate(draw, demo.sanitize(raw), font),
                font=font, fill=watch_color(raw),
            )
            y += line_h
        draw.rectangle([0, demo.H - 30, demo.W, demo.H], fill=demo.BAR)
        draw.text(
            (24, demo.H - 15), demo.truncate(draw, caption, small),
            font=small, fill=demo.BLUE, anchor="lm",
        )
        return img

    command = "foundry migrate demo --watch"
    for n in range(2, len(command) + 3, 2):
        frames.append(state(command[:n], []))
    for i in range(1, len(cycle0) + 1):
        for _ in range(2):
            frames.append(state(command, cycle0[:i]))
    for _ in range(16):
        frames.append(state(command, cycle0))
    marked = cycle0 + [marker]
    for _ in range(20):
        frames.append(state(command, marked))
    for i in range(1, len(cycle1) + 1):
        for _ in range(2):
            frames.append(state(command, cycle0 + [marker] + cycle1[:i]))
    for _ in range(36):
        frames.append(state(command, marked + cycle1))
    return frames


def main() -> int:
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("ffmpeg not found on PATH")
    binary = demo.find_binary()
    cycle0, cycle1 = capture_watch(binary)
    frames = demo.card_frames([
        ("foundry migrate --watch", 34, demo.FG, True),
        ("live incremental re-scan of a QNX 7.x tree", 18, demo.BLUE, False),
    ], hold=24)
    frames += watch_frames(cycle0, cycle1)
    frames += demo.card_frames([
        ("EDIT ONCE · ONLY THE CHANGED FILE RE-SCANS", 20, demo.FG, True),
        ("python scripts/make-watch-gif.py", 16, demo.BLUE, False),
    ], hold=30)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="foundry-watch-frames-") as tmp:
        tmp_path = Path(tmp)
        for i, frame in enumerate(frames):
            frame.save(tmp_path / f"frame{i:04d}.png")
        palette = tmp_path / "palette.png"
        subprocess.run([
            ffmpeg, "-y", "-v", "error", "-framerate", str(demo.FPS),
            "-i", str(tmp_path / "frame%04d.png"),
            "-vf", "palettegen=stats_mode=diff", str(palette),
        ], check=True)
        subprocess.run([
            ffmpeg, "-y", "-v", "error", "-framerate", str(demo.FPS),
            "-i", str(tmp_path / "frame%04d.png"), "-i", str(palette),
            "-lavfi", "paletteuse=dither=sierra2_4a", "-loop", "0", str(OUT),
        ], check=True)
    size_mb = OUT.stat().st_size / 1e6
    print(f"wrote {OUT} ({len(frames)} frames, {len(frames) / demo.FPS:.1f}s, {size_mb:.2f} MB)")
    if size_mb > 3:
        print("WARNING: exceeds the 3 MB budget (spec 16.6.2 discipline)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
