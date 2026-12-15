#!/usr/bin/env python3
"""Build the QNX Foundry visual asset set.

Source of truth : assets/svg/*.svg  (hand-authored here, vector)
Exports         : assets/png/*.png  (2x, via headless Chrome/Edge)

Palette and typography are lifted from the launch film so the README, the
film, and every diagram read as one brand.

Usage:
    python scripts/build_assets.py              # SVG + PNG
    python scripts/build_assets.py --svg-only   # SVG only
    python scripts/build_assets.py --only 03,09
"""
from __future__ import annotations

import argparse
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SVG_DIR = ROOT / "assets" / "svg"
PNG_DIR = ROOT / "assets" / "png"

# Brand, sampled from brag-output/work/render_launch.py
INK = "#03070C"
NAVY = "#060D17"
PANEL = "#0B1521"
LINE = "#1C3042"
LINE_SOFT = "#162635"
TEXT = "#EFF6FA"
BODY = "#9DB1C2"
MUTED = "#6C8497"
TEAL = "#8DE7D7"
INDIGO = "#A5ADFF"
AMBER = "#F2C365"
RED = "#F08A8A"

FONT = "Segoe UI, Inter, Helvetica Neue, sans-serif"
MONO = "Consolas, Cascadia Mono, SFMono-Regular, monospace"

CHROME_CANDIDATES = [
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
]


# --------------------------------------------------------------------------
# primitives
# --------------------------------------------------------------------------
def esc(value: str) -> str:
    return value.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


DEFS = f"""
<defs>
  <linearGradient id="bg" x1="0" y1="0" x2="0.3" y2="1">
    <stop offset="0" stop-color="#081421"/>
    <stop offset="0.52" stop-color="#050C15"/>
    <stop offset="1" stop-color="#03070C"/>
  </linearGradient>
  <linearGradient id="tile" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#0D1B2A"/>
    <stop offset="1" stop-color="#060D17"/>
  </linearGradient>
  <linearGradient id="hair" x1="0" y1="0" x2="1" y2="0">
    <stop offset="0" stop-color="{TEAL}" stop-opacity="0"/>
    <stop offset="0.18" stop-color="{TEAL}" stop-opacity="0.55"/>
    <stop offset="0.55" stop-color="{INDIGO}" stop-opacity="0.38"/>
    <stop offset="1" stop-color="{AMBER}" stop-opacity="0"/>
  </linearGradient>
  <radialGradient id="gTeal" cx="0.5" cy="0.5" r="0.5">
    <stop offset="0" stop-color="{TEAL}" stop-opacity="0.20"/>
    <stop offset="1" stop-color="{TEAL}" stop-opacity="0"/>
  </radialGradient>
  <radialGradient id="gIndigo" cx="0.5" cy="0.5" r="0.5">
    <stop offset="0" stop-color="{INDIGO}" stop-opacity="0.17"/>
    <stop offset="1" stop-color="{INDIGO}" stop-opacity="0"/>
  </radialGradient>
  <radialGradient id="gAmber" cx="0.5" cy="0.5" r="0.5">
    <stop offset="0" stop-color="{AMBER}" stop-opacity="0.15"/>
    <stop offset="1" stop-color="{AMBER}" stop-opacity="0"/>
  </radialGradient>
  <radialGradient id="vig" cx="0.5" cy="0.48" r="0.78">
    <stop offset="0.52" stop-color="#000000" stop-opacity="0"/>
    <stop offset="1" stop-color="#000000" stop-opacity="0.55"/>
  </radialGradient>
  <pattern id="grid" width="48" height="48" patternUnits="userSpaceOnUse">
    <path d="M 48 0 L 0 0 0 48" fill="none" stroke="#9DB9CC" stroke-opacity="0.055" stroke-width="1"/>
  </pattern>
  <filter id="grain" x="0" y="0" width="100%" height="100%">
    <feTurbulence type="fractalNoise" baseFrequency="0.82" numOctaves="2" seed="7" stitchTiles="stitch"/>
    <feColorMatrix type="saturate" values="0"/>
  </filter>
</defs>
"""


def doc(w: int, h: int, body: str, background: bool = True) -> str:
    bg = ""
    if background:
        bg = (
            f'<rect width="{w}" height="{h}" fill="url(#bg)"/>'
            f'<rect width="{w}" height="{h}" fill="url(#grid)"/>'
            f'<ellipse cx="{int(w * 0.78)}" cy="{-int(h * 0.12)}" rx="{int(w * 0.42)}" ry="{int(h * 0.5)}" fill="url(#gTeal)"/>'
            f'<ellipse cx="{int(w * 0.05)}" cy="{int(h * 1.02)}" rx="{int(w * 0.4)}" ry="{int(h * 0.55)}" fill="url(#gIndigo)"/>'
            f'<rect width="{w}" height="1" fill="url(#hair)"/>'
        )
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" '
        f'viewBox="0 0 {w} {h}" role="img">{DEFS}{bg}{body}</svg>'
    )


def text(x, y, value, size=18, fill=BODY, weight=400, anchor="start", mono=False,
         spacing=None, opacity=None, upper=False):
    family = MONO if mono else FONT
    letter = f' letter-spacing="{spacing}"' if spacing is not None else ""
    op = f' opacity="{opacity}"' if opacity is not None else ""
    content = esc(value.upper() if upper else value)
    return (
        f'<text x="{x}" y="{y}" font-family="{family}" font-size="{size}" '
        f'font-weight="{weight}" fill="{fill}" text-anchor="{anchor}"{letter}{op} '
        f'xml:space="preserve">{content}</text>'
    )


def eyebrow(x, y, value, color=TEAL, anchor="start", size=12):
    return text(x, y, value, size, color, 600, anchor, spacing="2.6", upper=True)


def headline(x, y, value, size=52, fill=TEXT, anchor="start", spacing="-1.4"):
    return text(x, y, value, size, fill, 700, anchor, spacing=spacing)


def sub(x, y, value, size=18, fill=BODY, anchor="start"):
    return text(x, y, value, size, fill, 400, anchor)


def mark(x, y, s=1.0, color=TEAL, tile=True):
    body = ""
    if tile:
        body += (
            f'<rect width="40" height="40" rx="10" fill="url(#tile)" '
            f'stroke="{LINE}" stroke-width="1"/>'
        )
    body += (
        f'<rect x="4" y="4" width="32" height="32" rx="8.2" fill="none" '
        f'stroke="{color}" stroke-width="2"/>'
        f'<polyline points="12.4,27.2 16.6,13.4 22.1,25.8 26.6,12.2" fill="none" '
        f'stroke="{color}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>'
    )
    return f'<g transform="translate({x},{y}) scale({s})">{body}</g>'


def brand(x, y, s=1.0, label="QNX FOUNDRY", color=TEXT):
    return mark(x, y, s) + text(
        x + 52 * s, y + 26 * s, label, 14 * s, color, 600, spacing="2.4"
    )


def chip_w(label, size=10, pad=14):
    return int(len(label) * size * 0.64 + pad * 2)


def chip(x, y, label, color=TEAL, size=10, filled=False, pad=14, right=False):
    w = chip_w(label, size, pad)
    if right:
        x = x - w
    h = size + 16
    fill_op = "1" if filled else "0.12"
    txt_fill = INK if filled else color
    return (
        f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{h / 2}" '
        f'fill="{color}" fill-opacity="{fill_op}" stroke="{color}" stroke-opacity="0.5"/>'
        + text(x + w / 2, y + h / 2 + size * 0.36, label, size, txt_fill, 600,
               "middle", spacing="1.4")
    )


def panel(x, y, w, h, r=16, fill=PANEL, stroke=LINE, accent=None, accent_w=4):
    body = (
        f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" '
        f'stroke="{stroke}" stroke-width="1"/>'
    )
    if accent:
        body += (
            f'<rect x="{x}" y="{y + 18}" width="{accent_w}" height="{h - 36}" '
            f'rx="{accent_w / 2}" fill="{accent}"/>'
        )
    return body


def stat(x, y, value, label, color=TEXT, size=24):
    return (
        text(x, y, value, size, color, 700, mono=True, spacing="-0.5")
        + text(x, y + 22, label, 10, MUTED, 600, spacing="1.9", upper=True)
    )


def arrow(x1, y1, x2, y2, color=LINE, width=1.6, dashed=False):
    dash = ' stroke-dasharray="5 7"' if dashed else ""
    ang = 4.4
    return (
        f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{color}" '
        f'stroke-width="{width}"{dash}/>'
        f'<path d="M {x2 - ang} {y2 - ang} L {x2} {y2} L {x2 - ang} {y2 + ang}" fill="none" '
        f'stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>'
    )


def page_head(kicker, title, subtitle=None, w=1600, title_size=44):
    out = eyebrow(96, 104, kicker)
    out += headline(92, 166, title, title_size)
    if subtitle:
        out += sub(96, 204, subtitle, 17)
    out += f'<line x1="96" y1="226" x2="{w - 96}" y2="226" stroke="{LINE_SOFT}" stroke-width="1"/>'
    return out


def foot(w, h, index, label):
    return (
        f'<line x1="96" y1="{h - 64}" x2="{w - 96}" y2="{h - 64}" stroke="{LINE_SOFT}" stroke-width="1"/>'
        + text(96, h - 38, "QNX FOUNDRY", 10, MUTED, 600, spacing="2.2")
        + text(w / 2, h - 38, label, 10, MUTED, 500, "middle", spacing="1.8", upper=True)
        + text(w - 96, h - 38, f"{index:02d} / 15", 10, MUTED, 600, "end", spacing="2.2")
    )


# --------------------------------------------------------------------------
# 01 - logo mark
# --------------------------------------------------------------------------
def asset_01():
    w = h = 512
    body = (
        f'<ellipse cx="256" cy="252" rx="206" ry="206" fill="url(#gTeal)" opacity="0.6"/>'
        f'<rect x="26" y="26" width="460" height="460" rx="116" fill="url(#tile)" stroke="{LINE}" stroke-width="2"/>'
        f'<rect x="42" y="27" width="428" height="1" fill="{TEAL}" fill-opacity="0.16"/>'
        f'<g transform="translate(106,106) scale(7.5)">'
        f'<rect x="4.5" y="4.5" width="31" height="31" rx="8.5" fill="none" stroke="{TEAL}" stroke-width="2.4"/>'
        f'<polyline points="12.2,27.4 16.6,12.8 22.2,25.9 26.9,11.6" fill="none" stroke="{TEAL}" '
        f'stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"/>'
        f'</g>'
        f'<text x="256" y="452" font-family="{FONT}" font-size="15" font-weight="600" '
        f'fill="{BODY}" text-anchor="middle" letter-spacing="5">FOUNDRY</text>'
    )
    return "01-logo-mark.svg", w, h, doc(w, h, body, background=False)


# --------------------------------------------------------------------------
# 02 - logo lockup
# --------------------------------------------------------------------------
def asset_02():
    w, h = 1200, 320
    body = (
        panel(40, 40, 1120, 240, 28, "url(#tile)", LINE)
        + f'<rect x="70" y="41" width="1060" height="1" fill="{TEAL}" fill-opacity="0.16"/>'
        + mark(92, 104, 2.55, TEAL, tile=False)
        + text(214, 154, "QNX FOUNDRY", 50, TEXT, 700, spacing="5.4")
        + text(217, 194, "THE QNX 8.0 DEVELOPER PLATFORM", 12, TEAL, 600, spacing="4.0")
        + f'<line x1="918" y1="100" x2="918" y2="220" stroke="{LINE}" stroke-width="1"/>'
        + text(1112, 138, "RUST  ·  APACHE-2.0", 11, BODY, 500, "end", spacing="2.2")
        + text(1112, 166, "PHASE 2 / 18", 11, MUTED, 600, "end", spacing="2.2")
        + text(1112, 200, "IN DEVELOPMENT", 10, AMBER, 600, "end", spacing="2.4")
    )
    return "02-logo-lockup.svg", w, h, doc(w, h, body, background=False)


# --------------------------------------------------------------------------
# 03 - hero banner
# --------------------------------------------------------------------------
def asset_03():
    w, h = 1600, 760
    tx, ty, tw, th = 952, 214, 552, 344
    term_lines = [
        ("$ foundry doctor --offline", TEXT),
        ("", BODY),
        ("foundry doctor — 39 checks", MUTED),
        ("", BODY),
        ("Environment Variables", BODY),
        ("  ✗ QNX_HOST is set    not set", RED),
        ("  ✗ QNX_TARGET is set    not set", RED),
        ("  ✗ QNX licence file is present    not found", RED),
        ("  – checks 3–5    skipped", MUTED),
        ("", BODY),
        ("QNX SDP 8.0 Installation", BODY),
        ("  – checks 7–10    skipped", MUTED),
        ("", BODY),
        ("1 passed · 10 failed · 1 warned · 23 skipped", BODY),
        ("", BODY),
        ("❌ ENVIRONMENT NOT READY     exit 2", RED),
    ]
    term = panel(tx, ty, tw, th, 14, "#07111C", "#243B4E")
    term += f'<circle cx="{tx + 20}" cy="{ty + 18}" r="4" fill="#FF656D"/>'
    term += f'<circle cx="{tx + 34}" cy="{ty + 18}" r="4" fill="#F9C757"/>'
    term += f'<circle cx="{tx + 48}" cy="{ty + 18}" r="4" fill="#68DC9D"/>'
    term += text(tx + tw / 2, ty + 22, "foundry — doctor", 11, MUTED, 500, "middle", mono=True)
    term += f'<line x1="{tx}" y1="{ty + 34}" x2="{tx + tw}" y2="{ty + 34}" stroke="#1B2E3F"/>'
    for i, (line, color) in enumerate(term_lines):
        if line:
            term += text(tx + 24, ty + 62 + i * 18.2, line, 12.5, color, 400, mono=True)

    body = (
        f'<ellipse cx="1250" cy="392" rx="360" ry="330" fill="url(#gTeal)" opacity="0.85"/>'
        f'<ellipse cx="180" cy="700" rx="420" ry="300" fill="url(#gIndigo)" opacity="0.65"/>'
        f'<circle cx="1230" cy="374" r="206" fill="none" stroke="{TEAL}" stroke-opacity="0.10"/>'
        f'<circle cx="1230" cy="374" r="266" fill="none" stroke="{TEAL}" stroke-opacity="0.065"/>'
        f'<circle cx="1230" cy="374" r="326" fill="none" stroke="{TEAL}" stroke-opacity="0.04"/>'
        + brand(96, 74, 1.0)
        + chip(1504, 72, "PHASE 2 · DOCTOR LIVE", TEAL, right=True)
        + eyebrow(98, 244, "QNX GLOBAL HACKATHON 2026 — CATEGORY 4")
        + headline(92, 346, "Diagnose.", 104, TEXT)
        + headline(92, 452, "Port.", 104, INDIGO)
        + headline(92, 558, "Prove.", 104, AMBER)
        + sub(96, 612, "One Rust CLI for QNX 8.0 — environment truth,", 21)
        + sub(96, 640, "Linux ports, and QEMU proof.", 21)
        + term
        + text(tx, ty + th + 30, "REAL COMMAND · ABRIDGED OUTPUT · EXIT 0 / 1 / 2", 10, MUTED, 600, spacing="2.0")
        + f'<line x1="96" y1="678" x2="1504" y2="678" stroke="{LINE}" stroke-width="1"/>'
        + stat(96, 722, "39", "CHECKS", TEXT, 24)
        + stat(286, 722, "9", "GROUPS", TEXT, 24)
        + stat(476, 722, "3", "VERDICTS", TEXT, 24)
        + stat(666, 722, "4", "SEVERITIES", TEXT, 24)
        + stat(856, 722, "0/1/2", "EXIT CODES", TEXT, 24)
        + text(1504, 722, "IN DEVELOPMENT", 10, MUTED, 600, "end", spacing="2.2")
    )
    return "03-hero-banner.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 04 - launch film poster
# --------------------------------------------------------------------------
def asset_04():
    w, h = 1920, 1080
    scan = "".join(
        f'<line x1="0" y1="{y}" x2="{w}" y2="{y}" stroke="#7FA6BC" stroke-opacity="0.026"/>'
        for y in range(0, h, 4)
    )
    corners = ""
    for cx, cy, dx, dy in [(64, 64, 1, 1), (w - 64, 64, -1, 1), (64, h - 64, 1, -1), (w - 64, h - 64, -1, -1)]:
        corners += (
            f'<path d="M {cx} {cy + 54 * dy} L {cx} {cy} L {cx + 54 * dx} {cy}" fill="none" '
            f'stroke="{TEAL}" stroke-opacity="0.32" stroke-width="1.4"/>'
        )
    body = (
        f'<ellipse cx="960" cy="620" rx="720" ry="520" fill="url(#gTeal)" opacity="0.42"/>'
        f'<ellipse cx="260" cy="180" rx="420" ry="320" fill="url(#gIndigo)" opacity="0.55"/>'
        f'<ellipse cx="1660" cy="920" rx="460" ry="340" fill="url(#gAmber)" opacity="0.32"/>'
        + f'<rect width="{w}" height="{h}" fill="url(#vig)"/>'
        + scan
        + f'<rect width="{w}" height="{h}" filter="url(#grain)" opacity="0.035"/>'
        + corners
        + brand(760, 104, 0.95)
        + eyebrow(960, 288, "QNX FOUNDRY — THE LAUNCH FILM", TEAL, "middle")
        + headline(960, 408, "Diagnose.", 124, TEXT, "middle")
        + headline(960, 528, "Port.", 124, INDIGO, "middle")
        + headline(960, 648, "Prove.", 124, AMBER, "middle")
        + sub(960, 716, "One workflow. For QNX 8.0.", 23, BODY, "middle")
        + f'<circle cx="960" cy="828" r="44" fill="{TEAL}" fill-opacity="0.08" stroke="{TEAL}" stroke-opacity="0.8"/>'
        + f'<path d="M 948 810 L 948 846 L 978 828 Z" fill="{TEAL}"/>'
        + text(960, 908, "WATCH THE 60-SECOND FILM", 12, TEXT, 600, "middle", spacing="3.4")
        + f'<line x1="640" y1="968" x2="1280" y2="968" stroke="{LINE}" stroke-width="1"/>'
        + text(640, 1002, "60 SECONDS · 1920×1080 · ORIGINAL SCORE", 10, MUTED, 500, spacing="2.0")
        + text(1280, 1002, "IN DEVELOPMENT", 10, MUTED, 600, "end", spacing="2.2")
    )
    return "04-launch-poster.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 05 - open graph card
# --------------------------------------------------------------------------
def asset_05():
    w, h = 1200, 630
    body = (
        f'<ellipse cx="1010" cy="180" rx="380" ry="300" fill="url(#gTeal)" opacity="0.8"/>'
        f'<ellipse cx="120" cy="620" rx="420" ry="300" fill="url(#gIndigo)" opacity="0.6"/>'
        + brand(72, 64, 0.9)
        + eyebrow(74, 194, "RUST CLI FOR QNX 8.0")
        + headline(68, 284, "Diagnose.", 62, TEXT)
        + headline(68, 350, "Port.", 62, INDIGO)
        + headline(68, 416, "Prove.", 62, AMBER)
        + sub(72, 476, "One workflow from environment truth to QEMU proof.", 18)
        + f'<g transform="translate(878,176) scale(5.6)" opacity="0.95">'
        f'<rect width="40" height="40" rx="10" fill="url(#tile)" stroke="{LINE}"/>'
        f'<rect x="4" y="4" width="32" height="32" rx="8.2" fill="none" stroke="{TEAL}" stroke-width="2"/>'
        f'<polyline points="12.4,27.2 16.6,13.4 22.1,25.8 26.6,12.2" fill="none" stroke="{TEAL}" '
        f'stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>'
        f'</g>'
        + f'<line x1="72" y1="540" x2="1128" y2="540" stroke="{LINE}" stroke-width="1"/>'
        + text(72, 578, "PHASE 2 · DOCTOR LIVE", 11, TEAL, 600, spacing="2.2")
        + text(1128, 578, "APACHE-2.0 · IN DEVELOPMENT", 11, MUTED, 600, "end", spacing="2.2")
    )
    return "05-og-card.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 06 - architecture
# --------------------------------------------------------------------------
def asset_06():
    w, h = 1600, 900
    L, R = 96, 1504
    inner = 1408
    body = page_head(
        "Architecture",
        "Six crates. One CLI. One C shim.",
        "Every layer below is a real crate boundary or a real target — not a folder convention.",
        w,
    )

    def row(y, bh, name, note, tag, tag_color, extra=""):
        out = panel(L, y, inner, bh, 14, "url(#tile)", LINE)
        out += f'<rect x="{L}" y="{y + 1}" width="3" height="{bh - 2}" fill="{tag_color}" opacity="0.55"/>'
        out += text(L + 26, y + 34, name, 21, TEXT, 600, mono=True)
        out += text(L + 26, y + 60, note, 13, BODY, 400)
        if tag:
            out += chip(R - 24, y + bh / 2 - 13, tag, tag_color, right=True)
        return out + extra

    # A: CLI
    body += row(246, 82, "foundry", "clap · command dispatch · report rendering · exit codes",
                "LIVE", TEAL)
    body += arrow(800, 328, 800, 348, LINE_SOFT)

    # B: core
    body += row(348, 92, "foundry-core", "config · doctor · report · paths · proc · sdp · qemu · ssh · git",
                "LIVE", TEAL)
    body += arrow(800, 440, 800, 460, LINE_SOFT)

    # C: four feature crates
    cw = 337
    gap = 20
    cards = [
        ("foundry-port", "Phase 5 · star feature", STUB_5 := "PLANNED", INDIGO),
        ("foundry-migrate", "Phase 6 · 7.x → 8.0", "PLANNED", INDIGO),
        ("foundry-analyze", "Phase 7 · buildfiles, slog2", "PLANNED", INDIGO),
        ("foundry-dashboard", "Phase 10 · live TUI", "PLANNED", INDIGO),
    ]
    for i, (name, note, tag, color) in enumerate(cards):
        x = L + i * (cw + gap)
        body += panel(x, 460, cw, 104, 14, "url(#tile)", LINE)
        body += text(x + 22, 496, name, 15, TEXT, 600, mono=True)
        body += text(x + 22, 520, note, 12, BODY)
        body += chip(x + 22, 534, tag, color, size=9)

    body += arrow(800, 564, 800, 584, LINE_SOFT)

    # D: C + assets
    dw = (inner - 2 * 16) / 3
    for i, (name, note, color) in enumerate([
        ("libqnxcompat (C)", "Linux → QNX API shim · Phase 4", AMBER),
        ("templates/", "scaffold output · Phase 3", AMBER),
        ("workloads/", "QNX demo apps · Phase 11", AMBER),
    ]):
        x = L + i * (dw + 16)
        body += panel(x, 584, dw, 80, 12, PANEL, LINE)
        body += text(x + 20, 614, name, 14, TEXT, 600, mono=True)
        body += text(x + 20, 636, note, 11.5, MUTED)

    body += arrow(800, 664, 800, 684, LINE_SOFT)

    # E: target platform
    body += panel(L, 684, inner, 96, 14, "#071019", LINE)
    body += text(L + 26, 718, "QNX 8.0 target surface", 15, TEXT, 600)
    body += text(L + 26, 744, "what doctor verifies, and what every later phase must build against", 12, MUTED)
    pills = ["SDP 8.0", "qcc / q++", "x86_64", "aarch64le", "QEMU 7+", "rustc 1.94"]
    px = R - 24
    for label in reversed(pills):
        px -= chip_w(label, 10) + 8
        body += chip(px, 714, label, TEAL, size=10, pad=13)

    body += text(96, 812, "RUST 1.94 · EDITION 2021 · APACHE-2.0", 10, MUTED, 600, spacing="2.0")
    body += foot(w, h, 6, "architecture")
    return "06-architecture.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 07 - three-phase workflow
# --------------------------------------------------------------------------
def asset_07():
    w, h = 1600, 780
    body = page_head(
        "Workflow",
        "Diagnose. Port. Prove.",
        "Each phase hands the next a machine-readable artifact — not a screenshot.",
        w,
    )
    cw, gap = 424, 68
    cards = [
        ("01", "DIAGNOSE", TEAL, "LIVE", [
            ("foundry doctor", "39 checks · 9 groups"),
            ("3 verdicts", "READY / PARTIAL / NOT_READY"),
            ("3 exit codes", "0 / 1 / 2 for CI"),
            ("3 flags", "--json · --offline · --fix"),
        ]),
        ("02", "PORT", INDIGO, "IN PROGRESS", [
            ("foundry scaffold", "4 project templates"),
            ("libqnxcompat", "epoll, eventfd, timerfd"),
            ("foundry port", "37-rule fix database"),
            ("foundry migrate", "QNX 7.x → 8.0 scanner"),
        ]),
        ("03", "PROVE", AMBER, "ROADMAP", [
            ("foundry qemu", "boot · deploy · run"),
            ("foundry trace", "tracelogger summary"),
            ("foundry dashboard", "live fleet TUI"),
            ("evidence", "verdict per workload"),
        ]),
    ]
    for i, (num, title, color, tag, items) in enumerate(cards):
        x = 96 + i * (cw + gap)
        body += panel(x, 250, cw, 392, 18, "url(#tile)", LINE)
        body += f'<rect x="{x}" y="{250}" width="{cw}" height="3" fill="{color}" opacity="0.7"/>'
        body += text(x + 28, 292, num, 12, color, 600, mono=True, spacing="2")
        body += text(x + 28, 340, title, 30, TEXT, 700, spacing="1.5")
        body += chip(x + 28, 358, tag, color, size=9)
        body += f'<line x1="{x + 28}" y1="396" x2="{x + cw - 28}" y2="396" stroke="{LINE}" stroke-width="1"/>'
        for j, (name, note) in enumerate(items):
            yy = 432 + j * 48
            body += text(x + 28, yy, name, 14, TEXT, 600)
            body += text(x + 28, yy + 19, note, 12, MUTED)
        if i < 2:
            body += arrow(x + cw + 14, 446, x + cw + gap - 14, 446, f"{LINE}")

    body += text(96, 690, "PHASE 2 SHIPPED · PHASE 3 IMPLEMENTED — COMPILE PROOF IS THE OPEN GATE", 10, MUTED, 600, spacing="1.9")
    body += foot(w, h, 7, "workflow")
    return "07-workflow.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 08 - porting loop
# --------------------------------------------------------------------------
def asset_08():
    w, h = 1600, 700
    body = page_head(
        "The porting loop · Phase 5",
        "Source. Build. Fix. Patch.",
        "37 rules, AST-level patches, and a rebuild that keeps going until it links.",
        w,
    )
    stages = [
        ("01", "SOURCE", "Detect the build system", ["CMake", "Autotools", "Meson · Make"], INDIGO),
        ("02", "BUILD", "Generate a QNX toolchain", ["qcc · sysroot", "cross target", "first error dump"], INDIGO),
        ("03", "FIX", "Match errors to rules", ["37-rule database", "AST patch or shim", "libqnxcompat"], TEAL),
        ("04", "PATCH", "Rebuild and report", ["iterate until link", "porting report", "upstream patch set"], AMBER),
    ]
    cw, gap = 334, 24
    for i, (num, title, desc, items, color) in enumerate(stages):
        x = 96 + i * (cw + gap)
        body += panel(x, 252, cw, 196, 16, "url(#tile)", LINE)
        body += text(x + 24, 288, num, 12, color, 700, mono=True, spacing="2")
        body += text(x + 24, 326, title, 24, TEXT, 700, spacing="1.2")
        body += text(x + 24, 352, desc, 12.5, BODY)
        body += f'<line x1="{x + 24}" y1="370" x2="{x + cw - 24}" y2="370" stroke="{LINE}" stroke-width="1"/>'
        for j, item in enumerate(items):
            body += text(x + 24, 396 + j * 18, item, 11.5, MUTED, mono=True)
        if i < 3:
            body += arrow(x + cw + 4, 350, x + cw + gap - 4, 350, LINE)

    # rebuild loop: 04 back to 02
    body += (
        f'<path d="M {96 + 3 * (cw + gap) + cw / 2} 460 L {96 + 3 * (cw + gap) + cw / 2} 494 '
        f'L {96 + cw + gap + cw / 2} 494 L {96 + cw + gap + cw / 2} 466" fill="none" '
        f'stroke="{TEAL}" stroke-opacity="0.45" stroke-width="1.4" stroke-dasharray="5 7"/>'
        + f'<path d="M {96 + cw + gap + cw / 2 - 4.5} 471 L {96 + cw + gap + cw / 2} 462 L {96 + cw + gap + cw / 2 + 4.5} 471" fill="none" stroke="{TEAL}" stroke-opacity="0.6" stroke-width="1.4" stroke-linecap="round"/>'
        + f'<rect x="{96 + 2 * (cw + gap) + 4}" y="477" width="248" height="17" rx="3" fill="#050B13"/>'
        + text(96 + 2 * (cw + gap) + 12, 488, "rebuild loop · bounded iterations", 11, MUTED, 500, mono=True)
    )

    body += panel(96, 522, 1408, 108, 16, "#071019", LINE)
    body += eyebrow(122, 552, "Every run emits", TEAL, size=10)
    outs = [("porting report", "JSON + Markdown"), ("git patch set", "upstream ready"), ("PR description", "copy-paste"), ("smoke test", "runs on QEMU")]
    ow = 1408 / 4
    for i, (name, note) in enumerate(outs):
        x = 96 + i * ow + 26
        body += text(x, 586, name, 14, TEXT, 600)
        body += text(x, 608, note, 11.5, MUTED)
    body += chip(1504 - 24, 542, "IN DEVELOPMENT", AMBER, size=10, right=True)

    body += foot(w, h, 8, "porting loop")
    return "08-porting-loop.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 09 - doctor verdict card
# --------------------------------------------------------------------------
def asset_09():
    w, h = 1600, 800
    body = page_head(
        "Doctor · output contract",
        "A checklist you can gate CI on.",
        "Human-readable by default, one JSON object with --json, three verdicts either way.",
        w,
    )

    tx, ty, tw, th = 96, 250, 748, 456
    body += panel(tx, ty, tw, th, 14, "#07111C", "#243B4E")
    body += f'<circle cx="{tx + 20}" cy="{ty + 18}" r="4" fill="#FF656D"/>'
    body += f'<circle cx="{tx + 34}" cy="{ty + 18}" r="4" fill="#F9C757"/>'
    body += f'<circle cx="{tx + 48}" cy="{ty + 18}" r="4" fill="#68DC9D"/>'
    body += text(tx + tw / 2, ty + 22, "foundry — doctor", 11, MUTED, 500, "middle", mono=True)
    body += f'<line x1="{tx}" y1="{ty + 34}" x2="{tx + tw}" y2="{ty + 34}" stroke="#1B2E3F"/>'

    lines = [
        ("$ foundry doctor", TEXT),
        ("", BODY),
        ("foundry doctor — 39 checks", MUTED),
        ("", BODY),
        ("Environment Variables", BODY),
        ("  ❌ QNX_HOST is set  QNX_HOST is not set", RED),
        ("  ❌ QNX_TARGET is set  QNX_TARGET is not set", RED),
        ("  – QNX_HOST points to a directory  skipped", MUTED),
        ("  – QNX_TARGET points to a directory  skipped", MUTED),
        ("  – PATH contains the QNX bin directory  skipped", MUTED),
        ("  ❌ QNX licence file is present  No QNX licence file found", RED),
        ("", BODY),
        ("QNX Compiler (qcc)", BODY),
        ("  – qcc binary exists  skipped", MUTED),
        ("  – qcc compiles a C program (x86_64)  skipped", MUTED),
        ("", BODY),
        ("What to fix", TEXT),
        ("QNX_HOST is set (#1 REQUIRED)", TEXT),
        ("  1. source <sdp-install-path>/qnxsdp-env.sh", BODY),
    ]
    y0 = ty + 54
    for i, (line, color) in enumerate(lines):
        if line:
            body += text(tx + 22, y0 + i * 15.4, line, 11.2, color, 400, mono=True)

    # verdict banner box, then the summary line exactly where the CLI prints it
    bx, by, bw, bh = tx + 20, ty + 342, tw - 40, 42
    body += (
        f'<rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="8" fill="{RED}" fill-opacity="0.07" '
        f'stroke="{RED}" stroke-opacity="0.45"/>'
        + text(bx + 16, by + 28, "❌  QNX FOUNDRY — ENVIRONMENT NOT READY", 11.5, RED, 600, mono=True)
        + text(bx + 16, by + 66, "1 passed · 10 failed · 1 warned · 23 skipped", 11.5, MUTED, 400, mono=True)
        + text(bx + 16, by + 84, "exit 2", 11.5, RED, 600, mono=True)
    )

    # verdict cards
    vx, vw = 888, 616
    verdicts = [
        ("READY", "0", TEAL, "every REQUIRED and RECOMMENDED check passed", "ship it"),
        ("PARTIAL", "1", AMBER, "a RECOMMENDED check failed", "core work continues"),
        ("NOT_READY", "2", RED, "a REQUIRED check failed", "stop and fix first"),
    ]
    for i, (name, code, color, desc, note) in enumerate(verdicts):
        y = 250 + i * 152
        body += panel(vx, y, vw, 136, 14, "url(#tile)", LINE, accent=color)
        body += text(vx + 32, y + 46, name, 26, TEXT, 700, mono=True, spacing="1.4")
        body += text(vx + 32, y + 76, desc, 13, BODY)
        body += text(vx + 32, y + 100, note, 11.5, MUTED)
        body += text(vx + vw - 34, y + 46, f"exit {code}", 15, color, 600, "end", mono=True)
        body += chip(vx + vw - 34, y + 90, "CI GATE" if i < 2 else "BLOCKING", color, size=9, right=True)

    body += text(96, 722, "OPTIONAL CHECKS NEVER CHANGE THE VERDICT — SPEC 2.14", 10, MUTED, 600, spacing="1.9")
    body += foot(w, h, 9, "doctor verdicts")
    return "09-doctor-verdict.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 10 - doctor check groups
# --------------------------------------------------------------------------
def asset_10():
    w, h = 1600, 940
    body = page_head(
        "Doctor · coverage",
        "39 checks, 9 groups, 3 layers.",
        "Environment first, seven groups in parallel, network last.",
        w,
    )
    groups = [
        ("01", "Environment Variables", "1–6", 6),
        ("02", "QNX SDP 8.0 Installation", "7–10", 4),
        ("03", "QNX Compiler (qcc)", "11–15", 5),
        ("04", "QNX Build Utilities", "16–19", 4),
        ("05", "Rust Toolchain & Targets", "20–25", 6),
        ("06", "QEMU Installation", "26–29", 4),
        ("07", "Host System Tools", "30–35", 6),
        ("08", "System Resources", "36–37", 2),
        ("09", "Network Connectivity", "38–39", 2),
    ]
    cw, ch, gap = 448, 158, 32
    for i, (num, name, rng, count) in enumerate(groups):
        col, rowi = i % 3, i // 3
        x = 96 + col * (cw + gap)
        y = 250 + rowi * (ch + 16)
        color = TEAL if i < 3 else (INDIGO if i < 7 else AMBER)
        body += panel(x, y, cw, ch, 14, "url(#tile)", LINE)
        body += text(x + 24, y + 30, num, 10.5, color, 600, mono=True, spacing="2")
        body += text(x + 24, y + 62, name, 16.5, TEXT, 600)
        body += text(x + 24, y + 86, f"checks {rng}", 11.5, MUTED, mono=True)
        body += text(x + cw - 24, y + 66, str(count), 40, color, 700, "end", mono=True, spacing="-2")
        # tick marks, one per check
        for k in range(count):
            body += (
                f'<rect x="{x + 24 + k * 9}" y="{y + 106}" width="5" height="16" rx="2.5" '
                f'fill="{color}" fill-opacity="0.55"/>'
            )

    # layer model
    body += panel(96, 786, 1408, 58, 12, "#071019", LINE)
    layers = [
        ("L1  sequential", "environment · checks 1–6", TEAL),
        ("L2  parallel", "7 groups via tokio::join!", INDIGO),
        ("L3  sequential last", "network · checks 38–39", AMBER),
    ]
    for i, (name, note, color) in enumerate(layers):
        x = 120 + i * 466
        body += f'<circle cx="{x}" cy="815" r="4" fill="{color}"/>'
        body += text(x + 16, 812, name, 12, TEXT, 600, mono=True)
        body += text(x + 16, 830, note, 10.5, MUTED)

    body += text(96, 764, "REAL RUN, WINDOWS HOST, NO QNX SDP → 10 FAILED · 1 WARNED · 23 SKIPPED", 10, MUTED, 600, spacing="1.9")
    body += foot(w, h, 10, "doctor coverage")
    return "10-doctor-groups.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 11 - CLI command map
# --------------------------------------------------------------------------
def asset_11():
    w, h = 1600, 800
    body = page_head(
        "Command surface",
        "Nine commands. Three implemented.",
        "config, doctor, and scaffold run end to end. The rest are registered, stubbed, and name their phase.",
        w,
    )
    rows = [
        ("foundry config init|show|validate", "layered TOML config · validation", "LIVE", TEAL, "P1"),
        ("foundry doctor", "39 environment checks · JSON · exit codes", "LIVE", TEAL, "P2"),
        ("foundry scaffold", "app · resmgr · service · port · CMake + Make", "LIVE", TEAL, "P3"),
        ("foundry port", "Linux → QNX porter · 37 rules", "STUB", INDIGO, "P5"),
        ("foundry migrate", "QNX 7.x → 8.0 breaking-change scan", "STUB", INDIGO, "P6"),
        ("foundry analyze", "buildfile linter · slog2 analyzer", "STUB", INDIGO, "P7"),
        ("foundry qemu", "boot · deploy · run · shell · stop", "STUB", AMBER, "P8"),
        ("foundry trace", "tracelogger capture · anomaly verdict", "STUB", AMBER, "P9"),
        ("foundry dashboard", "live fleet TUI", "STUB", AMBER, "P10"),
    ]
    y = 246
    for i, (cmd, desc, tag, color, phase) in enumerate(rows):
        yy = y + i * 50
        body += f'<rect x="96" y="{yy}" width="1408" height="50" rx="10" fill="{"#0B1521" if i % 2 == 0 else "none"}" fill-opacity="0.9"/>'
        body += f'<circle cx="122" cy="{yy + 25}" r="3.5" fill="{color}" fill-opacity="0.85"/>'
        body += text(142, yy + 25, cmd, 13.5, TEXT, 600, mono=True)
        body += text(142, yy + 41, desc, 11, MUTED)
        body += text(1290, yy + 29, phase, 11, MUTED, 600, "end", mono=True)
        body += chip(1504 - 16, yy + 12, tag, color, size=9, right=True)
        if i < 8:
            body += f'<line x1="96" y1="{yy + 50}" x2="1504" y2="{yy + 50}" stroke="{LINE_SOFT}"/>'

    body += text(96, 724, "SCAFFOLD GENERATES AND TESTS ITS FILES · COMPILING THEM NEEDS A QNX SDP (Q1 OPEN)", 10, MUTED, 600, spacing="1.9")
    body += foot(w, h, 11, "command surface")
    return "11-command-map.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 12 - repository map
# --------------------------------------------------------------------------
def asset_12():
    w, h = 1600, 820
    body = page_head(
        "Repository",
        "Where every phase lives.",
        "One workspace, six crates, and the C layer that ships beside them.",
        w,
    )
    rows = [
        ("forge/", "Cargo workspace · Rust 1.94 · edition 2021", "", MUTED),
        ("crates/foundry-cli", "CLI surface · clap · 9 commands", "LIVE", TEAL),
        ("crates/foundry-core", "config · doctor · report · paths · proc", "LIVE", TEAL),
        ("crates/foundry-port", "Linux → QNX porter", "P5", INDIGO),
        ("crates/foundry-migrate", "QNX 7.x → 8.0 migration scanner", "P6", INDIGO),
        ("crates/foundry-analyze", "buildfile linter · slog2 analyzer", "P7", INDIGO),
        ("crates/foundry-dashboard", "live fleet TUI", "P10", INDIGO),
        ("libqnxcompat/", "C compatibility library · Linux APIs on QNX", "P4", AMBER),
        ("templates/", "scaffold output · app, RM, service, port", "LIVE", TEAL),
        ("workloads/", "QNX demo workloads", "P11", AMBER),
        ("docs/", "plan · architecture · submission", "", MUTED),
        ("assets/", "this visual set · SVG + PNG", "", MUTED),
    ]
    for i, (path, note, tag, color) in enumerate(rows):
        y = 248 + i * 43
        if i == 0:
            body += text(96, y + 20, path, 15, TEXT, 600, mono=True)
        else:
            body += text(112, y + 20, "├── ", 14, "#2A4257", 400, mono=True)
            body += text(168, y + 20, path, 14, TEXT if tag else BODY, 500, mono=True)
        body += text(560, y + 20, note, 12, MUTED)
        if tag:
            body += chip(1504, y + 3, tag, color, size=9, right=True)
        body += f'<line x1="96" y1="{y + 33}" x2="1504" y2="{y + 33}" stroke="{LINE_SOFT}" stroke-opacity="0.7"/>'

    body += foot(w, h, 12, "repository")
    return "12-repo-map.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 13 - roadmap
# --------------------------------------------------------------------------
def asset_13():
    w, h = 1600, 800
    body = page_head(
        "Roadmap",
        "Eighteen phases. Three implemented.",
        "P0–P3 run today. Phase 3 is done when qcc compiles its output — that gate is still open.",
        w,
    )
    cols = [
        ("LIVE", "0 – 3", TEAL, "P3 tested · qcc build is the open gate", [
            ("P0", "bootstrap + CI", "workspace · clippy · rustfmt"),
            ("P1", "core infrastructure", "config · paths · logging"),
            ("P2", "foundry doctor", "39 checks · 3 verdicts"),
            ("P3", "foundry scaffold", "4 templates · CMake + Make"),
        ]),
        ("NEXT", "4 – 5", INDIGO, "designed, not built", [
            ("P4", "libqnxcompat", "Linux shims for QNX"),
            ("P5", "foundry port ★", "37-rule fix database"),
        ]),
        ("SCAN", "6 – 7", INDIGO, "designed, not built", [
            ("P6", "foundry migrate", "QNX 7 → 8 scan"),
            ("P7", "foundry analyze", "static analysis"),
        ]),
        ("PROVE", "8 – 10", AMBER, "designed, not built", [
            ("P8", "foundry qemu", "boot · deploy · run"),
            ("P9", "foundry trace", "tracelogger summary"),
            ("P10", "foundry dashboard", "live fleet TUI"),
        ]),
    ]
    cw, gap = 337, 20
    for i, (title, rng, color, note, items) in enumerate(cols):
        x = 96 + i * (cw + gap)
        body += panel(x, 250, cw, 348, 16, "url(#tile)", LINE)
        body += f'<rect x="{x}" y="250" width="{cw}" height="3" fill="{color}" opacity="0.75"/>'
        body += eyebrow(x + 24, 288, title, color, size=10)
        body += text(x + cw - 24, 288, rng, 11, MUTED, 600, "end", mono=True, spacing="1.4")
        for j, (code, name, sub) in enumerate(items):
            yy = 340 + j * 62
            body += text(x + 24, yy, code, 10.5, color, 600, mono=True)
            body += text(x + 60, yy, name, 14.5, TEXT, 500)
            body += text(x + 60, yy + 17, sub, 10.5, MUTED)
            if j < len(items) - 1:
                body += f'<line x1="{x + 24}" y1="{yy + 31}" x2="{x + cw - 24}" y2="{yy + 31}" stroke="{LINE_SOFT}"/>'
        body += text(x + 24, 578, note, 9.5, MUTED, 500, spacing="0.8")

    body += panel(96, 626, 1408, 76, 12, "#071019", LINE)
    body += eyebrow(122, 652, "Phases 11–17", TEAL, size=10)
    body += text(122, 678, "demo workloads · integration tests · docs · submission · hardening · stretch", 12, BODY)
    body += chip(1504 - 24, 646, "18 TOTAL", AMBER, size=10, right=True)

    body += foot(w, h, 13, "roadmap")
    return "13-roadmap.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 14 - QEMU proof loop
# --------------------------------------------------------------------------
def asset_14():
    w, h = 1600, 700
    body = page_head(
        "Proof loop · Phase 8",
        "Boot it. Run it. Prove it.",
        "Porting without execution evidence is a guess. This is the loop that closes it.",
        w,
    )
    steps = [
        ("01", "BOOT", "qemu-system-*", "3s to prompt", False),
        ("02", "DEPLOY", "scp · qnx target", "binary + assets", False),
        ("03", "RUN", "remote exec", "capture stdout", True),
        ("04", "CAPTURE", "exit code + log", "artifacts on disk", True),
        ("05", "VERDICT", "NORMAL / FAIL", "per workload", False),
    ]
    nw, gap = 240, 42
    start = 96 + (1408 - (5 * nw + 4 * gap)) / 2
    for i, (num, title, note, detail, _) in enumerate(steps):
        x = start + i * (nw + gap)
        color = TEAL if i < 2 else (INDIGO if i < 4 else AMBER)
        body += panel(x, 300, nw, 152, 14, "url(#tile)", LINE)
        body += text(x + 22, 332, num, 10.5, color, 600, mono=True, spacing="2")
        body += text(x + 22, 368, title, 21, TEXT, 700, spacing="1.2")
        body += text(x + 22, 392, note, 11, MUTED, mono=True)
        body += text(x + 22, 420, detail, 11, BODY)
        if i < 4:
            body += arrow(x + nw + 8, 376, x + nw + gap - 8, 376, LINE)

    # return arc
    last_x = start + 4 * (nw + gap) + nw / 2
    first_x = start + nw / 2
    body += (
        f'<path d="M {last_x} 452 L {last_x} 508 L {first_x} 508 L {first_x} 458" fill="none" '
        f'stroke="{AMBER}" stroke-opacity="0.45" stroke-width="1.4" stroke-dasharray="5 7"/>'
        + f'<path d="M {first_x - 4.5} 463 L {first_x} 454 L {first_x + 4.5} 463" fill="none" '
        f'stroke="{AMBER}" stroke-opacity="0.6" stroke-width="1.4" stroke-linecap="round"/>'
        + f'<rect x="753" y="490" width="94" height="16" rx="3" fill="#050B13"/>'
        + text(1600 / 2, 502, "next workload", 10.5, MUTED, 500, "middle", mono=True)
    )

    body += panel(96, 556, 1408, 78, 12, "#071019", LINE)
    cmds = ["qemu boot", "qemu deploy", "qemu run", "qemu shell", "qemu status", "qemu stop"]
    cx = 124
    for c in cmds:
        body += chip(cx, 578, c, MUTED, size=10, pad=12)
        cx += chip_w(c, 10, 12) + 12
    body += chip(1504 - 24, 578, "ROADMAP", AMBER, size=10, right=True)

    body += foot(w, h, 14, "proof loop")
    return "14-qemu-loop.svg", w, h, doc(w, h, body)


# --------------------------------------------------------------------------
# 15 - libqnxcompat
# --------------------------------------------------------------------------
def asset_15():
    w, h = 1600, 840
    body = page_head(
        "libqnxcompat · Phase 4",
        "Linux APIs, QNX semantics.",
        "A standalone C library, so ported code stops special-casing the platform.",
        w,
    )
    body += text(96, 272, "LINUX API", 10, MUTED, 600, spacing="2.2")
    body += text(1504, 272, "QNX 8.0 NATIVE", 10, MUTED, 600, "end", spacing="2.2")
    body += f'<line x1="96" y1="284" x2="1504" y2="284" stroke="{LINE_SOFT}"/>'

    rows = [
        ("epoll_create / epoll_wait", "ionotify + MsgReceive pulse loop"),
        ("eventfd", "pipe pair + SIGEV notification"),
        ("timerfd_create", "timer_create + pulse delivery"),
        ("memfd_create", "shm_open + unlink-on-close"),
        ("getrandom", "random() seeded from /dev/random"),
        ("accept4", "accept + fcntl flags"),
        ("pipe2", "pipe + fcntl flags"),
        ("MSG_NOSIGNAL", "explicit SIGPIPE discipline"),
        ("sched_setaffinity", "ThreadCtl(_NTO_TCTL_RUNMASK)"),
    ]
    for i, (linux, qnx) in enumerate(rows):
        y = 312 + i * 46
        if i % 2 == 0:
            body += f'<rect x="96" y="{y - 24}" width="1408" height="46" rx="8" fill="{PANEL}" fill-opacity="0.85"/>'
        body += text(120, y, linux, 13.5, TEXT, 500, mono=True)
        body += text(760, y, "→", 14, TEAL, 600, "middle")
        body += text(800, y, qnx, 13, BODY, 400, mono=True)

    body += f'<line x1="96" y1="726" x2="1504" y2="726" stroke="{LINE_SOFT}"/>'
    body += text(96, 750, "SHIPS AS BOTH STATIC AND SHARED · CLEAN PUBLIC HEADERS · NO QNX CONDITIONALS IN USER CODE", 10, MUTED, 600, spacing="1.8")
    body += chip(1504, 734, "ROADMAP", AMBER, size=10, right=True)
    body += foot(w, h, 15, "libqnxcompat")
    return "15-libqnxcompat.svg", w, h, doc(w, h, body)


ASSETS = [
    asset_01, asset_02, asset_03, asset_04, asset_05,
    asset_06, asset_07, asset_08, asset_09, asset_10,
    asset_11, asset_12, asset_13, asset_14, asset_15,
]


def find_chrome() -> str | None:
    for path in CHROME_CANDIDATES:
        if Path(path).exists():
            return path
    return shutil.which("chrome") or shutil.which("msedge")


def render_png(chrome: str, svg_path: Path, png_path: Path, w: int, h: int, transparent: bool):
    with tempfile.TemporaryDirectory(prefix="foundry-chrome-") as profile:
        cmd = [
            chrome,
            "--headless=new",
            "--disable-gpu",
            "--hide-scrollbars",
            "--no-first-run",
            "--disable-extensions",
            "--force-device-scale-factor=2",
            f"--window-size={w},{h}",
            f"--user-data-dir={profile}",
            f"--screenshot={png_path}",
            svg_path.as_uri(),
        ]
        if transparent:
            cmd.insert(-1, "--default-background-color=00000000")
        result = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
        if not png_path.exists():
            raise RuntimeError(f"Chrome failed for {svg_path.name}: {result.stderr[-800:]}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--svg-only", action="store_true")
    parser.add_argument("--only", default="")
    args = parser.parse_args()

    SVG_DIR.mkdir(parents=True, exist_ok=True)
    PNG_DIR.mkdir(parents=True, exist_ok=True)

    chrome = find_chrome()
    if not chrome and not args.svg_only:
        raise SystemExit("Chrome/Edge not found; install one or pass --svg-only")

    only = {n.strip() for n in args.only.split(",") if n.strip()}
    for fn in ASSETS:
        name, w, h, svg = fn()
        if only and name.split("-")[0] not in only:
            continue
        svg_path = SVG_DIR / name
        svg_path.write_text(svg, encoding="utf-8")
        if not args.svg_only:
            png_path = PNG_DIR / name.replace(".svg", ".png")
            transparent = name.startswith(("01-", "02-"))
            render_png(chrome, svg_path, png_path, w, h, transparent)
        print(f"{name}  {w}x{h}")


if __name__ == "__main__":
    main()
