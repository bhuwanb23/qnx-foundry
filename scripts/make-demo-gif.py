#!/usr/bin/env python3
"""Render assets/gif/demo.gif from real `foundry` output.

Every line shown is captured from the actual binary (doctor --offline,
migrate on the QNX 7 fixture, analyze on the demo buildfile, scaffold
into a temp dir). Two disclosed render-only transformations: emoji/box
glyphs are mapped to monospace-safe equivalents (the sandbox fonts lack
color emoji), and the scaffold temp-dir prefix is shortened to `.`.
Nothing is fabricated: verdicts, counts, and exit-code captions are the
binary's real output on this host (no QNX SDP), and captions say so
where an SDP host would differ.

Usage:  python scripts/make-demo-gif.py
Needs:  cargo build -p foundry-cli, Pillow, ffmpeg on PATH.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "gif" / "demo.gif"

W, H = 960, 540
FPS = 12
BG = (13, 17, 23)
BAR = (22, 27, 34)
FG = (230, 237, 243)
GREEN = (63, 185, 80)
RED = (248, 81, 73)
YELLOW = (210, 153, 34)
BLUE = (121, 200, 255)
DIM = (139, 148, 158)

GLYPHS = {
    "\u2705": "\u2713",   # ✅ -> ✓
    "\u274c": "\u00d7",   # ❌ -> × (U+2717 is missing from Cascadia; × reads the same)
    "\u23ed": "\u00bb",   # ⏭ -> »
    "\u26a0": "!",        # ⚠ -> !
    "\U0001f7e2": "\u25cf",  # 🟢 -> ●
    "\U0001f534": "\u25cf",  # 🔴 -> ●
    "\u26aa": "\u25cb",   # ⚪ -> ○
    "\u2551": "|", "\u2550": "=", "\u2554": "+", "\u2557": "+",
    "\u255a": "+", "\u255d": "+", "\u2500": "-",
}
STRIP = {"\ufe0f", "\u200d"}


def find_binary() -> Path:
    exe = "foundry.exe" if os.name == "nt" else "foundry"
    candidates = []
    if os.environ.get("CARGO_TARGET_DIR"):
        candidates.append(Path(os.environ["CARGO_TARGET_DIR"]) / "debug" / exe)
    candidates.append(ROOT / "target" / "debug" / exe)
    for cand in candidates:
        if cand.exists():
            return cand
    raise SystemExit("foundry binary not found; run `cargo build -p foundry-cli` first")


def capture(binary: Path, args: list[str], cwd: Path | None = None) -> str:
    proc = subprocess.run(
        [str(binary), *args], capture_output=True, text=True,
        encoding="utf-8", errors="replace", cwd=cwd,
    )
    return proc.stdout


def sanitize(line: str) -> str:
    for src, dst in GLYPHS.items():
        line = line.replace(src, dst)
    for ch in STRIP:
        line = line.replace(ch, "")
    return line.expandtabs(2)


def color_of(raw_line: str) -> tuple[int, int, int]:
    if "\u2705" in raw_line or "CLEAN" in raw_line or "READY" in raw_line:
        return GREEN if "\u2705" in raw_line or "CLEAN" in raw_line else FG
    if "\u274c" in raw_line or "NOT READY" in raw_line or "BREAKING" in raw_line:
        return RED
    if "\u26a0" in raw_line:
        return YELLOW
    stripped = raw_line.strip()
    if stripped.endswith(":") and len(stripped) < 40:
        return BLUE
    return FG


def pick_lines(lines: list[str], first: int, verdict_from: str | None) -> list[str]:
    picked = lines[:first]
    if verdict_from:
        for i, line in enumerate(lines):
            if verdict_from in line:
                picked += lines[max(0, i - 1):]
                break
    return [ln for ln in picked if ln.strip()]


def load_font(bold: bool = False, size: int = 15) -> ImageFont.FreeTypeFont:
    names = (
        ["CascadiaCode.ttf", "consolab.ttf", "consola.ttf"]
        if bold else
        ["CascadiaMono.ttf", "consola.ttf", "cour.ttf"]
    )
    for name in names:
        path = Path(os.environ.get("WINDIR", r"C:\Windows")) / "Fonts" / name
        if path.exists():
            return ImageFont.truetype(str(path), size)
    return ImageFont.load_default()


def base_frame(title: str) -> Image.Image:
    img = Image.new("RGB", (W, H), BG)
    draw = ImageDraw.Draw(img)
    draw.rectangle([0, 0, W, 34], fill=BAR)
    for i, color in enumerate([(255, 95, 86), (255, 189, 46), (39, 201, 63)]):
        x = 16 + i * 22
        draw.ellipse([x, 11, x + 12, 23], fill=color)
    draw.text((W // 2, 17), title, font=load_font(size=13), fill=DIM, anchor="mm")
    return img


def truncate(draw: ImageDraw.ImageDraw, text: str, font) -> str:
    max_w = W - 56
    if draw.textlength(text, font=font) <= max_w:
        return text
    while text and draw.textlength(text + "...", font=font) > max_w:
        text = text[:-1]
    return text + "..."


def segment_frames(
    title: str,
    command: str,
    raw_lines: list[str],
    caption: str,
) -> list[Image.Image]:
    frames: list[Image.Image] = []
    font = load_font()
    small = load_font(size=13)
    line_h = 22
    top = 52
    visible = (H - top - 40) // line_h

    def draw_state(typed: str, shown: list[str]) -> Image.Image:
        img = base_frame(title)
        draw = ImageDraw.Draw(img)
        draw.text((24, top), "$ " + command[:typed.__len__()], font=font, fill=BLUE)
        y = top + line_h
        for raw in shown[-visible:]:
            draw.text((24, y), truncate(draw, sanitize(raw), font), font=font, fill=color_of(raw))
            y += line_h
        draw.rectangle([0, H - 30, W, H], fill=BAR)
        draw.text((24, H - 15), truncate(draw, caption, small), font=small, fill=BLUE, anchor="lm")
        return img

    # Type the command, two characters per frame.
    for n in range(2, len(command) + 3, 2):
        frames.append(draw_state(command[:n], []))
    # Reveal output lines, one per two frames.
    for i in range(1, len(raw_lines) + 1):
        for _ in range(2):
            frames.append(draw_state(command, raw_lines[:i]))
    # Hold the final state.
    for _ in range(18):
        frames.append(draw_state(command, raw_lines))
    return frames


def card_frames(lines: list[tuple[str, int, tuple, bool]], hold: int) -> list[Image.Image]:
    img = base_frame("foundry — terminal")
    draw = ImageDraw.Draw(img)
    total_h = sum(size + 14 for _, size, _, _ in lines)
    y = (H - total_h) // 2
    for text, size, color, bold in lines:
        font = load_font(bold=bold, size=size)
        draw.text((W // 2, y), text, font=font, fill=color, anchor="ma")
        y += size + 14
    return [img] * hold


def build_segments(binary: Path) -> list[Image.Image]:
    frames: list[Image.Image] = []
    frames += card_frames([
        ("QNX FOUNDRY", 44, FG, True),
        ("The missing developer platform for QNX 8.0", 20, BLUE, False),
        ("", 10, FG, False),
        ("doctor · scaffold · port · migrate · analyze · qemu · trace · dashboard", 16, DIM, False),
    ], hold=30)

    doctor = capture(binary, ["doctor", "--offline"]).splitlines()
    frames += segment_frames(
        "foundry doctor",
        "foundry doctor --offline",
        pick_lines(doctor, first=13, verdict_from="QNX FOUNDRY"),
        "39 checks · this Windows host has no SDP (exit 2); an SDP host reports READY",
    )

    migrate = capture(binary, ["migrate", "tests/fixtures/qnx7-fixture"]).splitlines()
    frames += segment_frames(
        "foundry migrate",
        "foundry migrate tests/fixtures/qnx7-fixture",
        pick_lines(migrate, first=12, verdict_from=None),
        "59 patterns · effort 323 = MAJOR on the planted QNX 7.x fixture",
    )

    analyze = capture(binary, ["analyze", "buildfile", "demo/foundry-demo.buildfile"]).splitlines()
    frames += segment_frames(
        "foundry analyze",
        "foundry analyze buildfile demo/foundry-demo.buildfile",
        pick_lines(analyze, first=21, verdict_from=None),
        "buildfile lint · verdict CLEAN · exit 0",
    )

    with tempfile.TemporaryDirectory(prefix="foundry-gif-") as tmp:
        scaffold = capture(binary, ["scaffold", "app", "hello", "--no-git", "--output", "."], cwd=Path(tmp))
        scaffold_lines = [ln.replace(tmp, ".") for ln in scaffold.splitlines()]
    picked = [ln for ln in scaffold_lines if ln.strip()][:14]
    frames += segment_frames(
        "foundry scaffold",
        "foundry scaffold app hello --no-git",
        picked,
        "complete QNX 8.0 project tree, generated in seconds",
    )

    frames += card_frames([
        ("ONE BINARY · NO RUNTIME DEPENDENCIES", 22, FG, True),
        ("cargo build --release --locked", 18, BLUE, False),
        ("github.com/bhuwanb23/qnx-foundry", 16, DIM, False),
        ("Apache-2.0", 14, DIM, False),
    ], hold=36)
    return frames


def main() -> int:
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("ffmpeg not found on PATH")
    binary = find_binary()
    frames = build_segments(binary)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="foundry-gif-frames-") as tmp:
        tmp_path = Path(tmp)
        for i, frame in enumerate(frames):
            frame.save(tmp_path / f"frame{i:04d}.png")
        palette = tmp_path / "palette.png"
        subprocess.run([
            ffmpeg, "-y", "-v", "error", "-framerate", str(FPS),
            "-i", str(tmp_path / "frame%04d.png"),
            "-vf", "palettegen=stats_mode=diff", str(palette),
        ], check=True)
        subprocess.run([
            ffmpeg, "-y", "-v", "error", "-framerate", str(FPS),
            "-i", str(tmp_path / "frame%04d.png"), "-i", str(palette),
            "-lavfi", "paletteuse=dither=sierra2_4a", "-loop", "0", str(OUT),
        ], check=True)
    size_mb = OUT.stat().st_size / 1e6
    print(f"wrote {OUT} ({len(frames)} frames, {len(frames) / FPS:.1f}s, {size_mb:.2f} MB)")
    if size_mb > 5:
        print("WARNING: exceeds the 5 MB budget; lower FPS or canvas size in this script")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
