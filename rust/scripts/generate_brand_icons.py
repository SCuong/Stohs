#!/usr/bin/env python3
"""
Generate precision-crafted, multi-resolution Stohs brand icon assets
('Interlocking Crop-Aperture' mark) without generic letters or AI-slop gradients.

Outputs under rust/assets/icons/:
  - stohs.svg / stohs-white.svg
  - stohs-256.png / stohs-white-256.png
  - stohs.ico / stohs-white.ico (PNG-compressed 32bpp entries: 16, 20, 24, 32, 48, 64, 128, 256)
"""

from __future__ import annotations

import argparse
import io
import struct
from pathlib import Path
from PIL import Image, ImageDraw

ICO_SIZES = [16, 20, 24, 32, 48, 64, 128, 256]
SUPERSAMPLE = 8


def make_rounded_rect_mask(size: int, pad: float, radius: float) -> Image.Image:
    mask = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(mask)
    d.rounded_rectangle([pad, pad, size - 1 - pad, size - 1 - pad], radius=radius, fill=255)
    return mask


def render_color_icon(target_px: int) -> Image.Image:
    ss = SUPERSAMPLE
    w = target_px * ss
    pad = max(1, round(target_px * 0.04)) * ss
    inner = w - 2 * pad
    radius = inner * 0.23

    # Subtle architectural dark-graphite vertical gradient base (no harsh neon)
    base = Image.new("RGBA", (w, w), (0, 0, 0, 0))
    grad = Image.new("RGBA", (w, w), (0, 0, 0, 0))
    gd = ImageDraw.Draw(grad)
    top_rgb = (24, 31, 44)
    bot_rgb = (13, 17, 26)
    for y in range(w):
        t = y / max(1, w - 1)
        r = round(top_rgb[0] * (1 - t) + bot_rgb[0] * t)
        g = round(top_rgb[1] * (1 - t) + bot_rgb[1] * t)
        b = round(top_rgb[2] * (1 - t) + bot_rgb[2] * t)
        gd.line([(0, y), (w - 1, y)], fill=(r, g, b, 255))

    squircle_mask = make_rounded_rect_mask(w, pad, radius)
    base.paste(grad, (0, 0), squircle_mask)

    bd = ImageDraw.Draw(base)
    # Crisp 1px-equivalent hairline inner highlight for edge legibility on both light & dark themes
    stroke_edge = max(ss // 2, round(target_px * 0.018 * ss))
    bd.rounded_rectangle(
        [pad, pad, w - 1 - pad, w - 1 - pad],
        radius=radius,
        outline=(58, 72, 96, 200),
        width=stroke_edge,
    )

    # Optical tuning for small icon legibility (explicit architectural gap `g` between white & blue blades)
    if target_px <= 20:
        margin_frac = 0.21
        thick_frac = 0.125
        gap_frac = 0.065
        reticle_frac = 0.165
        corner_r = max(1.0, target_px * 0.04) * ss
    elif target_px <= 32:
        margin_frac = 0.22
        thick_frac = 0.115
        gap_frac = 0.060
        reticle_frac = 0.16
        corner_r = max(1.5, target_px * 0.038) * ss
    else:
        margin_frac = 0.23
        thick_frac = 0.105
        gap_frac = 0.055
        reticle_frac = 0.15
        corner_r = max(2.0, target_px * 0.035) * ss

    span_frac = 1.0 - 2.0 * margin_frac
    arm_len_frac = span_frac - thick_frac - gap_frac

    m = pad + inner * margin_frac
    right_m = w - pad - inner * margin_frac
    arm = inner * arm_len_frac
    thick = inner * thick_frac

    # Top-Left L-bracket (cool titanium white #F8FAFC)
    white = (248, 250, 252, 255)
    # Horizontal top bar + vertical left bar with rounded outer join
    bd.rounded_rectangle([m, m, m + arm, m + thick], radius=corner_r, fill=white)
    bd.rounded_rectangle([m, m, m + thick, m + arm], radius=corner_r, fill=white)

    # Bottom-Right L-bracket (Stohs Fluent Cerulean #0EA5E9)
    cerulean = (14, 165, 233, 255)
    bd.rounded_rectangle([right_m - arm, right_m - thick, right_m, right_m], radius=corner_r, fill=cerulean)
    bd.rounded_rectangle([right_m - thick, right_m - arm, right_m, right_m], radius=corner_r, fill=cerulean)

    # Center optical capture reticle (luminous sky #38BDF8)
    ret_sz = inner * reticle_frac
    cx, cy = w * 0.5, w * 0.5
    bd.rounded_rectangle(
        [cx - ret_sz * 0.5, cy - ret_sz * 0.5, cx + ret_sz * 0.5, cy + ret_sz * 0.5],
        radius=max(1.0, corner_r * 0.65),
        fill=(56, 189, 248, 255),
    )

    return base.resize((target_px, target_px), Image.Resampling.LANCZOS)


def render_white_tray_icon(target_px: int) -> Image.Image:
    ss = SUPERSAMPLE
    w = target_px * ss
    pad = max(1, round(target_px * 0.11)) * ss
    span = w - 2 * pad

    img = Image.new("RGBA", (w, w), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    if target_px <= 24:
        arm = span * 0.56
        thick = span * 0.18
        ret = span * 0.24
        cr = max(1.0, target_px * 0.05) * ss
    else:
        arm = span * 0.54
        thick = span * 0.165
        ret = span * 0.22
        cr = max(2.0, target_px * 0.045) * ss

    white = (255, 255, 255, 255)
    m = float(pad)
    rm = float(w - pad)

    # Top-left & Bottom-right interlocking crop blades
    d.rounded_rectangle([m, m, m + arm, m + thick], radius=cr, fill=white)
    d.rounded_rectangle([m, m, m + thick, m + arm], radius=cr, fill=white)
    d.rounded_rectangle([rm - arm, rm - thick, rm, rm], radius=cr, fill=white)
    d.rounded_rectangle([rm - thick, rm - arm, rm, rm], radius=cr, fill=white)

    # Center optical reticle
    cx, cy = w * 0.5, w * 0.5
    d.rounded_rectangle(
        [cx - ret * 0.5, cy - ret * 0.5, cx + ret * 0.5, cy + ret * 0.5],
        radius=max(1.0, cr * 0.7),
        fill=white,
    )

    return img.resize((target_px, target_px), Image.Resampling.LANCZOS)


def encode_ico(images: list[Image.Image]) -> bytes:
    """Pack PNG-compressed 32bpp images into a standard Windows .ico container."""
    png_blobs: list[tuple[int, bytes]] = []
    for im in images:
        buf = io.BytesIO()
        im.save(buf, format="PNG", optimize=True)
        png_blobs.append((im.width, buf.getvalue()))

    count = len(png_blobs)
    header = struct.pack("<HHH", 0, 1, count)
    offset = 6 + 16 * count
    entries = bytearray()
    payload = bytearray()

    for size_px, blob in png_blobs:
        dim = 0 if size_px >= 256 else size_px
        entries.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset))
        payload.extend(blob)
        offset += len(blob)

    return bytes(header + entries + payload)


def write_svg_assets(out_dir: Path) -> None:
    color_svg = """<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <defs>
    <linearGradient id="stohs-bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#181F2C"/>
      <stop offset="100%" stop-color="#0D111A"/>
    </linearGradient>
  </defs>
  <rect x="10" y="10" width="236" height="236" rx="54" fill="url(#stohs-bg)" stroke="#3A4860" stroke-width="3"/>
  <!-- Top-left crop blade -->
  <path d="M64 64h78a9 9 0 0 1 0 25H89v53a9 9 0 0 1-25 0V64z" fill="#F8FAFC"/>
  <!-- Bottom-right crop blade -->
  <path d="M192 192h-78a9 9 0 0 1 0-25h53v-53a9 9 0 0 1 25 0v78z" fill="#0EA5E9"/>
  <!-- Center optical focus reticle -->
  <rect x="110" y="110" width="36" height="36" rx="6" fill="#38BDF8"/>
</svg>
"""
    white_svg = """<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <path d="M30 30h106a11 11 0 0 1 0 32H62v74a11 11 0 0 1-32 0V30z" fill="#FFFFFF"/>
  <path d="M226 226H120a11 11 0 0 1 0-32h74v-74a11 11 0 0 1 32 0v106z" fill="#FFFFFF"/>
  <rect x="106" y="106" width="44" height="44" rx="8" fill="#FFFFFF"/>
</svg>
"""
    (out_dir / "stohs.svg").write_text(color_svg, encoding="utf-8")
    (out_dir / "stohs-white.svg").write_text(white_svg, encoding="utf-8")


def build_preview_sheet(
    color_imgs: dict[int, Image.Image], white_imgs: dict[int, Image.Image], preview_path: Path
) -> None:
    sheet_w, sheet_h = 920, 420
    sheet = Image.new("RGBA", (sheet_w, sheet_h), (24, 24, 27, 255))
    d = ImageDraw.Draw(sheet)

    # Light strip on right half to verify legibility on light Windows 11 taskbar/Desktop
    d.rectangle([460, 0, sheet_w, sheet_h], fill=(243, 244, 247, 255))

    # Color hero 256px scaled cleanly to 160px on dark & light halves
    hero = color_imgs[256].resize((140, 140), Image.Resampling.LANCZOS)
    sheet.paste(hero, (30, 30), hero)
    sheet.paste(hero, (490, 30), hero)

    # Small taskbar strip simulation (16, 20, 24, 32, 48 @ 1x and 2x)
    x_dark = 200
    x_light = 655
    for sz in [48, 32, 24, 20, 16]:
        c_im = color_imgs[sz]
        sheet.paste(c_im, (x_dark, 40), c_im)
        sheet.paste(c_im, (x_light, 40), c_im)

        w_im = white_imgs[sz]
        sheet.paste(w_im, (x_dark, 115), w_im)
        # Zoomed 4x inspection row (dark only for white tray, both for color)
        c_zoom = c_im.resize((sz * 3, sz * 3), Image.Resampling.NEAREST)
        sheet.paste(c_zoom, (30 + (48 - sz) * 0, 220), c_zoom)
        x_dark += sz + 14
        x_light += sz + 14

    # Render crisp zoomed strip for 16, 24, 32, 48 cleanly
    d.rectangle([0, 200, sheet_w, sheet_h], fill=(20, 22, 28, 255))
    d.rectangle([460, 200, sheet_w, sheet_h], fill=(235, 238, 244, 255))
    zx = 30
    for sz in [16, 24, 32, 48]:
        zoomed = color_imgs[sz].resize((sz * 3, sz * 3), Image.Resampling.NEAREST)
        sheet.paste(zoomed, (zx, 220), zoomed)
        zoomed_l = color_imgs[sz].resize((sz * 3, sz * 3), Image.Resampling.NEAREST)
        sheet.paste(zoomed_l, (490 + zx - 30, 220), zoomed_l)
        zx += sz * 3 + 20

    # White tray icon strip at 16, 24, 32 (dark taskbar strip)
    wx = 30
    for sz in [16, 24, 32]:
        wz = white_imgs[sz].resize((sz * 2, sz * 2), Image.Resampling.NEAREST)
        sheet.paste(wz, (wx, 345), wz)
        wx += sz * 2 + 20

    preview_path.parent.mkdir(parents=True, exist_ok=True)
    sheet.save(preview_path, format="PNG")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--out-dir",
        default=str(Path(__file__).resolve().parents[1] / "assets" / "icons"),
    )
    parser.add_argument("--preview", default="")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    color_imgs = {sz: render_color_icon(sz) for sz in ICO_SIZES}
    white_imgs = {sz: render_white_tray_icon(sz) for sz in ICO_SIZES}

    color_imgs[256].save(out_dir / "stohs-256.png", format="PNG", optimize=True)
    white_imgs[256].save(out_dir / "stohs-white-256.png", format="PNG", optimize=True)

    (out_dir / "stohs.ico").write_bytes(encode_ico([color_imgs[s] for s in ICO_SIZES]))
    (out_dir / "stohs-white.ico").write_bytes(encode_ico([white_imgs[s] for s in ICO_SIZES]))
    write_svg_assets(out_dir)

    if args.preview:
        build_preview_sheet(color_imgs, white_imgs, Path(args.preview))

    print(f"Generated Stohs brand icons in {out_dir}")


if __name__ == "__main__":
    main()
