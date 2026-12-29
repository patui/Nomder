#!/usr/bin/env python3
"""Deterministic offline OKLCH theme generator for Nomder (#227).

Pure Python 3 standard library; no runtime generation or network access.
Generates crates/nomder-core/src/theme/generated.rs from a single reviewed
OKLCH source specification with sRGB gamut mapping and WCAG contrast floors.
"""
from __future__ import annotations

import argparse
import math
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "nomder-core" / "src" / "theme" / "generated.rs"

Rgb = tuple[int, int, int]
Rgba = tuple[int, int, int, int]


def srgb_to_linear_channel(v: int) -> float:
    s = v / 255.0
    if s <= 0.04045:
        return s / 12.92
    return ((s + 0.055) / 1.055) ** 2.4


def linear_to_srgb_channel(c: float) -> int:
    c = max(0.0, min(1.0, c))
    if c <= 0.0031308:
        s = 12.92 * c
    else:
        s = 1.055 * (c ** (1.0 / 2.4)) - 0.055
    return max(0, min(255, int(round(s * 255.0))))


def luminance(rgb: Rgb) -> float:
    r, g, b = rgb
    return (
        0.2126 * srgb_to_linear_channel(r)
        + 0.7152 * srgb_to_linear_channel(g)
        + 0.0722 * srgb_to_linear_channel(b)
    )


def contrast_ratio(a: Rgb, b: Rgb) -> float:
    la = luminance(a)
    lb = luminance(b)
    hi = max(la, lb)
    lo = min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def oklch_to_linear_srgb(l: float, c: float, h_deg: float) -> tuple[float, float, float]:
    h = math.radians(h_deg)
    a = c * math.cos(h)
    b = c * math.sin(h)
    l_ = l + 0.3963377774 * a + 0.2158037573 * b
    m_ = l - 0.1055613458 * a - 0.0638541728 * b
    s_ = l - 0.0894841775 * a - 1.2914855480 * b
    ll = l_ * l_ * l_
    mm = m_ * m_ * m_
    ss = s_ * s_ * s_
    r = +4.0767416621 * ll - 3.3077115913 * mm + 0.2309699292 * ss
    g = -1.2684380046 * ll + 2.6097574011 * mm - 0.3413193965 * ss
    bl = -0.0041960863 * ll - 0.7034186147 * mm + 1.7076147010 * ss
    return (r, g, bl)


def in_srgb_gamut(rgb_lin: tuple[float, float, float]) -> bool:
    eps = 1e-6
    return all(-eps <= ch <= 1.0 + eps for ch in rgb_lin)


def oklch_to_rgb(l: float, c: float, h_deg: float) -> Rgb:
    l = max(0.0, min(1.0, l))
    c = max(0.0, c)
    raw = oklch_to_linear_srgb(l, c, h_deg)
    if not in_srgb_gamut(raw):
        lo, hi = 0.0, c
        for _ in range(36):
            mid = 0.5 * (lo + hi)
            if in_srgb_gamut(oklch_to_linear_srgb(l, mid, h_deg)):
                lo = mid
            else:
                hi = mid
        raw = oklch_to_linear_srgb(l, lo, h_deg)
    return (
        linear_to_srgb_channel(raw[0]),
        linear_to_srgb_channel(raw[1]),
        linear_to_srgb_channel(raw[2]),
    )


def ensure_contrast(
    l: float,
    c: float,
    h_deg: float,
    backgrounds: list[Rgb],
    min_ratio: float,
    dark_mode: bool,
    *,
    prefer_lighter: bool | None = None,
) -> Rgb:
    """Adjust OKLCH lightness deterministically until contrast >= min_ratio on all backgrounds."""
    if prefer_lighter is None:
        prefer_lighter = dark_mode

    def min_cr(rgb: Rgb) -> float:
        return min(contrast_ratio(rgb, bg) for bg in backgrounds)

    initial = oklch_to_rgb(l, c, h_deg)
    if min_cr(initial) >= min_ratio:
        return initial

    target_l = 1.0 if prefer_lighter else 0.0
    # Verify extreme converges
    extreme = oklch_to_rgb(target_l, c * 0.25 if target_l in (0.0, 1.0) else c, h_deg)
    if min_cr(extreme) < min_ratio:
        extreme_bw = (255, 255, 255) if prefer_lighter else (0, 0, 0)
        if min_cr(extreme_bw) < min_ratio:
            raise RuntimeError(
                f"Cannot converge contrast >= {min_ratio:.2f} for OKLCH({l:.3f},{c:.3f},{h_deg:.1f}) "
                f"against {backgrounds}"
            )
        return extreme_bw

    lo, hi = (l, target_l) if prefer_lighter else (target_l, l)
    best = extreme
    for _ in range(40):
        mid = 0.5 * (lo + hi)
        cand = oklch_to_rgb(mid, c, h_deg)
        if min_cr(cand) >= min_ratio:
            best = cand
            if prefer_lighter:
                hi = mid
            else:
                lo = mid
        else:
            if prefer_lighter:
                lo = mid
            else:
                hi = mid
    if min_cr(best) < min_ratio:
        raise RuntimeError(
            f"Quantized RGB {best} failed contrast >= {min_ratio:.2f} against {backgrounds}"
        )
    return best


def pick_contrast_fg(bg: Rgb, min_ratio: float) -> Rgb:
    white = (255, 255, 255)
    black = (12, 13, 15)
    cw = contrast_ratio(white, bg)
    cb = contrast_ratio(black, bg)
    if cw >= min_ratio and cw >= cb:
        return white
    if cb >= min_ratio:
        return black
    if cw >= cb:
        return white
    return (0, 0, 0)


# Reviewed source palette definitions in OKLCH.
# Neutral Standard Light & Dark pin the exact existing Nomder default workspace pixels.
THEMES = [
    {
        "id": "Neutral",
        "slug": "neutral",
        "base_hue": 258.0,
        "base_chroma_light": 0.004,
        "base_chroma_dark": 0.006,
        "accent_hue": 252.0,
        "accent_chroma": 0.16,
        "pin_light": {
            "canvas": (255, 255, 255),
            "surface": (247, 247, 247),
            "divider": (230, 230, 230),
            "chrome_icon": (106, 114, 130),
        },
        "pin_dark": {
            "canvas": (30, 31, 34),
            "surface": (42, 43, 45),
            "divider": (56, 57, 59),
            "chrome_icon": (176, 183, 193),
        },
    },
    {
        "id": "Warm",
        "slug": "warm",
        "base_hue": 76.0,
        "base_chroma_light": 0.015,
        "base_chroma_dark": 0.014,
        "accent_hue": 52.0,
        "accent_chroma": 0.15,
        "pin_light": {},
        "pin_dark": {},
    },
    {
        "id": "Matcha",
        "slug": "matcha",
        "base_hue": 146.0,
        "base_chroma_light": 0.013,
        "base_chroma_dark": 0.013,
        "accent_hue": 152.0,
        "accent_chroma": 0.14,
        "pin_light": {},
        "pin_dark": {},
    },
    {
        "id": "Tide",
        "slug": "tide",
        "base_hue": 226.0,
        "base_chroma_light": 0.013,
        "base_chroma_dark": 0.015,
        "accent_hue": 230.0,
        "accent_chroma": 0.15,
        "pin_light": {},
        "pin_dark": {},
    },
]

REQUIRED_RGB_TOKENS = [
    "canvas",
    "surface",
    "surface_secondary",
    "surface_hover",
    "surface_pressed",
    "surface_selected",
    "surface_overlay",
    "divider",
    "border",
    "border_strong",
    "focus_ring",
    "chrome_icon",
    "scrollbar_thumb",
    "scrollbar_thumb_hover",
    "text_primary",
    "text_secondary",
    "text_muted",
    "text_inverse",
    "accent",
    "accent_fg",
    "link",
    "selected_bg",
    "selected_fg",
    "caret",
    "current_line",
    "gutter_bg",
    "gutter_fg",
    "gutter_active_fg",
    "added_bg",
    "added_fg",
    "removed_bg",
    "removed_fg",
    "warning_bg",
    "warning_fg",
    "success_fg",
    "error_bg",
    "error_fg",
    "quote_border",
    "quote_text",
    "inline_code_bg",
    "code_block_bg",
    "table_header_bg",
    "table_border",
    "find_match_bg",
    "find_active_bg",
    "syntax_keyword",
    "syntax_string",
    "syntax_comment",
    "syntax_number",
    "syntax_function",
    "syntax_type",
    "syntax_operator",
]


def build_variant(spec: dict, dark: bool, high_contrast: bool) -> tuple[dict[str, Rgb], Rgba]:
    h = spec["base_hue"]
    c = spec["base_chroma_dark"] if dark else spec["base_chroma_light"]
    ah = spec["accent_hue"]
    ac = spec["accent_chroma"]
    pins = spec["pin_dark"] if (dark and not high_contrast) else (spec["pin_light"] if (not dark and not high_contrast) else {})

    # Surfaces
    if dark:
        canvas = pins.get("canvas") or oklch_to_rgb(0.19 if high_contrast else 0.235, c * (0.6 if high_contrast else 1.0), h)
        surface = pins.get("surface") or oklch_to_rgb(0.24 if high_contrast else 0.285, c * (0.7 if high_contrast else 1.0), h)
        surface_secondary = oklch_to_rgb(0.27 if high_contrast else 0.31, c, h)
        surface_hover = oklch_to_rgb(0.32 if high_contrast else 0.34, c * 1.1, h)
        surface_pressed = oklch_to_rgb(0.37 if high_contrast else 0.38, c * 1.2, h)
        surface_overlay = oklch_to_rgb(0.22 if high_contrast else 0.27, c, h)
        code_block_bg = oklch_to_rgb(0.23 if high_contrast else 0.275, c, h)
        inline_code_bg = oklch_to_rgb(0.29 if high_contrast else 0.32, c, h)
        table_header_bg = oklch_to_rgb(0.26 if high_contrast else 0.295, c, h)
        current_line = oklch_to_rgb(0.25 if high_contrast else 0.28, c * 1.1, h)
        gutter_bg = surface
        selected_bg = oklch_to_rgb(0.34 if high_contrast else 0.36, max(0.05, ac * 0.45), ah)
        surface_selected = selected_bg
        added_bg = oklch_to_rgb(0.27 if high_contrast else 0.30, 0.055, 148.0)
        removed_bg = oklch_to_rgb(0.27 if high_contrast else 0.30, 0.06, 22.0)
        warning_bg = oklch_to_rgb(0.29 if high_contrast else 0.32, 0.055, 82.0)
        error_bg = oklch_to_rgb(0.27 if high_contrast else 0.30, 0.065, 24.0)
        find_match_bg = oklch_to_rgb(0.39, 0.09, 88.0)
        find_active_bg = oklch_to_rgb(0.49, 0.13, 72.0)
        scrim = (0, 0, 0, 140 if high_contrast else 110)
    else:
        canvas = pins.get("canvas") or oklch_to_rgb(0.995 if high_contrast else 0.985, c * (0.45 if high_contrast else 1.0), h)
        surface = pins.get("surface") or oklch_to_rgb(0.96 if high_contrast else 0.962, c * (0.7 if high_contrast else 1.0), h)
        surface_secondary = oklch_to_rgb(0.935 if high_contrast else 0.945, c * 1.1, h)
        surface_hover = oklch_to_rgb(0.90 if high_contrast else 0.922, c * 1.1, h)
        surface_pressed = oklch_to_rgb(0.86 if high_contrast else 0.892, c * 1.2, h)
        surface_overlay = oklch_to_rgb(0.995 if high_contrast else 0.99, c * 0.5, h)
        code_block_bg = oklch_to_rgb(0.955 if high_contrast else 0.962, c * 1.0, h)
        inline_code_bg = oklch_to_rgb(0.925 if high_contrast else 0.935, c * 1.1, h)
        table_header_bg = oklch_to_rgb(0.94 if high_contrast else 0.952, c * 1.0, h)
        current_line = oklch_to_rgb(0.95 if high_contrast else 0.96, c * 1.1, h)
        gutter_bg = surface
        selected_bg = oklch_to_rgb(0.88 if high_contrast else 0.91, max(0.045, ac * 0.35), ah)
        surface_selected = selected_bg
        added_bg = oklch_to_rgb(0.935 if high_contrast else 0.945, 0.045, 148.0)
        removed_bg = oklch_to_rgb(0.935 if high_contrast else 0.945, 0.045, 22.0)
        warning_bg = oklch_to_rgb(0.94 if high_contrast else 0.95, 0.055, 86.0)
        error_bg = oklch_to_rgb(0.935 if high_contrast else 0.945, 0.05, 24.0)
        find_match_bg = oklch_to_rgb(0.90, 0.11, 92.0)
        find_active_bg = oklch_to_rgb(0.80, 0.15, 70.0)
        scrim = (0, 0, 0, 115 if high_contrast else 80)

    core_bgs = [canvas, surface, surface_secondary, surface_overlay]
    code_bgs = [canvas, code_block_bg, inline_code_bg]
    principal_floor = 7.2 if high_contrast else 4.7
    secondary_floor = 5.2 if high_contrast else 4.6
    ui_floor = 4.6 if high_contrast else 3.1

    # Borders & chrome
    # Standard chrome dividers stay as subtle as the pinned Neutral default
    # (~1.25:1 light and ~1.4:1 dark against the canvas) while keeping the theme
    # hue. The old 0.62/0.50 starting lightness already exceeded the 1.25 floor,
    # so Warm, Matcha, and Tide drew ~3.5:1 (light) and ~2.8:1 (dark) lines (#265).
    # High-contrast variants keep the stronger generated divider.
    if high_contrast:
        divider_lightness, divider_floor = (0.50 if dark else 0.62), 3.1
    else:
        divider_lightness, divider_floor = (0.34 if dark else 0.91), 1.10
    divider = pins.get("divider") or (
        ensure_contrast(divider_lightness, c, h, [canvas, surface], divider_floor, dark)
    )
    border = ensure_contrast(0.45 if dark else 0.72, c, h, [canvas, surface], 3.1 if high_contrast else 1.5, dark)
    border_strong = ensure_contrast(0.62 if dark else 0.50, c, h, [canvas, surface], ui_floor, dark)
    focus_ring = ensure_contrast(0.70 if dark else 0.50, ac, ah, [canvas, surface], ui_floor, dark)
    chrome_icon = pins.get("chrome_icon") or ensure_contrast(
        0.74 if dark else 0.48, c * 1.2, h, [surface, canvas], 4.6 if high_contrast else 3.5, dark
    )
    scrollbar_thumb = ensure_contrast(0.48 if dark else 0.70, c, h, [canvas], 2.2 if high_contrast else 1.4, dark)
    scrollbar_thumb_hover = ensure_contrast(0.60 if dark else 0.55, c, h, [canvas], 3.1 if high_contrast else 2.0, dark)

    # Text hierarchy
    text_primary = ensure_contrast(0.95 if dark else 0.20, c * 0.6, h, core_bgs + [current_line], principal_floor, dark)
    text_secondary = ensure_contrast(0.80 if dark else 0.36, c * 0.8, h, core_bgs, secondary_floor, dark)
    text_muted = ensure_contrast(0.72 if dark else 0.44, c * 0.8, h, core_bgs, secondary_floor, dark)
    text_inverse = pick_contrast_fg(text_primary, principal_floor)

    accent_floor = 7.2 if high_contrast else ui_floor
    accent = ensure_contrast(0.76 if (dark and high_contrast) else (0.68 if dark else (0.38 if high_contrast else 0.50)), ac, ah, [canvas, surface], accent_floor, dark)
    accent_fg = pick_contrast_fg(accent, principal_floor if high_contrast else 4.6)
    link = ensure_contrast(0.74 if dark else 0.46, ac, ah, core_bgs + [code_block_bg], principal_floor if high_contrast else 4.7, dark)
    selected_fg = ensure_contrast(0.96 if dark else 0.18, c * 0.5, h, [selected_bg], principal_floor if high_contrast else 4.7, dark)

    # Editor & gutter
    caret = ensure_contrast(0.78 if dark else 0.44, ac, ah, [canvas, current_line], ui_floor, dark)
    gutter_fg = ensure_contrast(0.70 if dark else 0.46, c * 0.8, h, [gutter_bg, canvas], secondary_floor, dark)
    gutter_active_fg = ensure_contrast(0.92 if dark else 0.24, c * 0.6, h, [gutter_bg, canvas], principal_floor, dark)

    # Status & diff
    added_fg = ensure_contrast(0.78 if dark else 0.38, 0.14, 148.0, [added_bg, canvas], principal_floor if high_contrast else 4.7, dark)
    removed_fg = ensure_contrast(0.78 if dark else 0.40, 0.15, 22.0, [removed_bg, canvas], principal_floor if high_contrast else 4.7, dark)
    warning_fg = ensure_contrast(0.82 if dark else 0.40, 0.14, 78.0, [warning_bg, canvas], principal_floor if high_contrast else 4.7, dark)
    success_fg = ensure_contrast(0.78 if dark else 0.40, 0.14, 148.0, [canvas, surface], principal_floor if high_contrast else 4.7, dark)
    error_fg = ensure_contrast(0.78 if dark else 0.42, 0.16, 24.0, [error_bg, canvas], principal_floor if high_contrast else 4.7, dark)

    # Markdown roles
    quote_border = ensure_contrast(0.62 if dark else 0.54, ac * 0.5, ah, [canvas], ui_floor, dark)
    quote_text = ensure_contrast(0.78 if dark else 0.38, c * 0.8, h, [canvas, surface_secondary], secondary_floor, dark)
    table_border = border_strong if high_contrast else border

    # Syntax tokens (WCAG >= 4.5:1 standard, >= 7.0:1 high contrast on canvas & code surfaces)
    syntax_floor = principal_floor if high_contrast else 4.7
    syntax_keyword = ensure_contrast(0.75 if dark else 0.44, 0.15, 302.0, code_bgs, syntax_floor, dark)
    syntax_string = ensure_contrast(0.76 if dark else 0.42, 0.13, 146.0, code_bgs, syntax_floor, dark)
    syntax_comment = ensure_contrast(0.71 if dark else 0.46, c * 0.9, h, code_bgs, secondary_floor, dark)
    syntax_number = ensure_contrast(0.78 if dark else 0.44, 0.14, 58.0, code_bgs, syntax_floor, dark)
    syntax_function = ensure_contrast(0.76 if dark else 0.44, 0.14, 248.0, code_bgs, syntax_floor, dark)
    syntax_type = ensure_contrast(0.76 if dark else 0.42, 0.13, 198.0, code_bgs, syntax_floor, dark)
    syntax_operator = ensure_contrast(0.76 if dark else 0.44, 0.12, 16.0, code_bgs, syntax_floor, dark)

    tokens: dict[str, Rgb] = {
        "canvas": canvas,
        "surface": surface,
        "surface_secondary": surface_secondary,
        "surface_hover": surface_hover,
        "surface_pressed": surface_pressed,
        "surface_selected": surface_selected,
        "surface_overlay": surface_overlay,
        "divider": divider,
        "border": border,
        "border_strong": border_strong,
        "focus_ring": focus_ring,
        "chrome_icon": chrome_icon,
        "scrollbar_thumb": scrollbar_thumb,
        "scrollbar_thumb_hover": scrollbar_thumb_hover,
        "text_primary": text_primary,
        "text_secondary": text_secondary,
        "text_muted": text_muted,
        "text_inverse": text_inverse,
        "accent": accent,
        "accent_fg": accent_fg,
        "link": link,
        "selected_bg": selected_bg,
        "selected_fg": selected_fg,
        "caret": caret,
        "current_line": current_line,
        "gutter_bg": gutter_bg,
        "gutter_fg": gutter_fg,
        "gutter_active_fg": gutter_active_fg,
        "added_bg": added_bg,
        "added_fg": added_fg,
        "removed_bg": removed_bg,
        "removed_fg": removed_fg,
        "warning_bg": warning_bg,
        "warning_fg": warning_fg,
        "success_fg": success_fg,
        "error_bg": error_bg,
        "error_fg": error_fg,
        "quote_border": quote_border,
        "quote_text": quote_text,
        "inline_code_bg": inline_code_bg,
        "code_block_bg": code_block_bg,
        "table_header_bg": table_header_bg,
        "table_border": table_border,
        "find_match_bg": find_match_bg,
        "find_active_bg": find_active_bg,
        "syntax_keyword": syntax_keyword,
        "syntax_string": syntax_string,
        "syntax_comment": syntax_comment,
        "syntax_number": syntax_number,
        "syntax_function": syntax_function,
        "syntax_type": syntax_type,
        "syntax_operator": syntax_operator,
    }
    missing = [k for k in REQUIRED_RGB_TOKENS if k not in tokens]
    if missing:
        raise RuntimeError(f"Missing required tokens: {missing}")

    # Independent verification of generated quantized sRGB contrast floors
    def assert_cr(fg_name: str, bg_name: str, floor: float) -> None:
        cr = contrast_ratio(tokens[fg_name], tokens[bg_name])
        if cr < floor:
            raise RuntimeError(
                f"{spec['id']} (dark={dark}, hc={high_contrast}): "
                f"{fg_name} on {bg_name} contrast {cr:.2f} < {floor:.2f}"
            )

    p_floor = 7.0 if high_contrast else 4.5
    for bg in ("canvas", "surface", "surface_secondary", "surface_overlay"):
        assert_cr("text_primary", bg, p_floor)
        assert_cr("text_secondary", bg, 4.5)
        assert_cr("text_muted", bg, 4.5)
    assert_cr("link", "canvas", p_floor)
    assert_cr("accent_fg", "accent", p_floor if high_contrast else 4.5)
    assert_cr("selected_fg", "selected_bg", p_floor if high_contrast else 4.5)
    assert_cr("added_fg", "added_bg", p_floor if high_contrast else 4.5)
    assert_cr("removed_fg", "removed_bg", p_floor if high_contrast else 4.5)
    assert_cr("warning_fg", "warning_bg", p_floor if high_contrast else 4.5)
    assert_cr("error_fg", "error_bg", p_floor if high_contrast else 4.5)
    assert_cr("gutter_fg", "gutter_bg", 4.5)
    assert_cr("gutter_active_fg", "gutter_bg", p_floor)
    assert_cr("focus_ring", "canvas", 3.0)
    assert_cr("caret", "canvas", 3.0)
    assert_cr("border_strong", "canvas", 3.0)
    for syn in (
        "syntax_keyword",
        "syntax_string",
        "syntax_number",
        "syntax_function",
        "syntax_type",
        "syntax_operator",
    ):
        assert_cr(syn, "canvas", p_floor)
        assert_cr(syn, "code_block_bg", p_floor)
    assert_cr("syntax_comment", "canvas", 4.5)
    assert_cr("syntax_comment", "code_block_bg", 4.5)

    return tokens, scrim


def fmt_rgb(rgb: Rgb) -> str:
    return f"Rgb::new({rgb[0]}, {rgb[1]}, {rgb[2]})"


def fmt_rgba(rgba: Rgba) -> str:
    return f"Rgba::new({rgba[0]}, {rgba[1]}, {rgba[2]}, {rgba[3]})"


def render_rust() -> str:
    lines = [
        "// @generated by scripts/generate_themes.py — DO NOT EDIT BY HAND.",
        "// Regenerate with: python3 scripts/generate_themes.py",
        "// Verify determinism with: python3 scripts/generate_themes.py --check",
        "",
        "use super::{Rgb, Rgba, ThemeId, ThemeTokens};",
        "",
    ]

    match_arms = []
    for spec in THEMES:
        for dark in (False, True):
            for hc in (False, True):
                tokens, scrim = build_variant(spec, dark, hc)
                mode_tag = ("DARK" if dark else "LIGHT") + ("_HIGH" if hc else "_STD")
                const_name = f"{spec['slug'].upper()}_{mode_tag}"
                lines.append(f"pub const {const_name}: ThemeTokens = ThemeTokens {{")
                items = [f"{k}: {fmt_rgb(tokens[k])}" for k in REQUIRED_RGB_TOKENS] + [f"scrim: {fmt_rgba(scrim)}"]
                for idx in range(0, len(items), 3):
                    lines.append("    " + ", ".join(items[idx : idx + 3]) + ",")
                lines.append("};")
                lines.append("")
                match_arms.append(
                    f"        (ThemeId::{spec['id']}, {str(dark).lower()}, {str(hc).lower()}) => &{const_name},"
                )

    lines.append("pub fn lookup(id: ThemeId, dark: bool, high_contrast: bool) -> &'static ThemeTokens {")
    lines.append("    match (id, dark, high_contrast) {")
    lines.extend(match_arms)
    lines.append("    }")
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate Nomder OKLCH built-in themes.")
    parser.add_argument("--check", action="store_true", help="Fail if generated.rs differs from generator output.")
    args = parser.parse_args(argv)

    rendered = render_rust()
    if args.check:
        if not OUTPUT.exists():
            print(f"MISSING: {OUTPUT}", file=sys.stderr)
            return 1
        existing = OUTPUT.read_text(encoding="utf-8")
        if existing != rendered:
            print(f"OUT OF DATE: {OUTPUT} differs from deterministic generator output", file=sys.stderr)
            return 1
        print(f"OK: {OUTPUT} matches deterministic OKLCH generator ({len(THEMES) * 4} variants)")
        return 0

    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(rendered, encoding="utf-8")
    print(f"Generated {OUTPUT} ({len(THEMES) * 4} variants, {len(rendered)} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
