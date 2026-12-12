#!/usr/bin/env python3
"""Build Contact icons from one path. Requires Pillow and resvg-py (0.5.0)."""

from __future__ import annotations

import argparse
import io
import struct
from pathlib import Path
from resvg_py import svg_to_bytes
from PIL import Image, ImageDraw

ICO_SIZES = [16, 20, 24, 32, 48, 64, 128, 256]

# Contact, study 29. The selected inner shape is repeated at (+41, +41).
CONTACT = (
    "M4 48Q4 4 48 4H73V52Q73 73 52 73H4Z "
    "M16 58H58V16Q16 16 16 58Z M27 53H53V27Q27 27 27 53Z "
    "M68 94H94V68Q68 68 68 94Z"
)


def artwork(white: bool, size: int = 256) -> str:
    # Widen the counter at tray sizes to avoid losing the selected region.
    path = CONTACT if size > 32 else CONTACT.replace("M16 58H58V16Q16 16 16 58Z",
                                                     "M14 62H62V14Q14 14 14 62Z")
    tile = "" if white else (
        '<rect x="1" y="1" width="98" height="98" rx="22" '
        'fill="#141a25" stroke="#596272" stroke-width="2"/>'
    )
    view = "0 0 100 100" if white else "-13 -13 126 126"
    # Keep the tile at full scale while insetting only the mark.
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 100 100">'
        f'{tile}<svg width="100" height="100" viewBox="{view}">'
        f'<path fill="#fff" fill-rule="evenodd" d="{path}"/></svg></svg>\n'
    )


def render(white: bool, size: int) -> Image.Image:
    png = svg_to_bytes(svg_string=artwork(white, size), width=size * 8, skip_system_fonts=True)
    with Image.open(io.BytesIO(png)) as im:
        return im.convert("RGBA").resize((size, size), Image.Resampling.LANCZOS)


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

    color_imgs = {sz: render(False, sz) for sz in ICO_SIZES}
    white_imgs = {sz: render(True, sz) for sz in ICO_SIZES}

    color_imgs[256].save(out_dir / "stohs-256.png", format="PNG", optimize=True)
    white_imgs[256].save(out_dir / "stohs-white-256.png", format="PNG", optimize=True)

    (out_dir / "stohs.ico").write_bytes(encode_ico([color_imgs[s] for s in ICO_SIZES]))
    (out_dir / "stohs-white.ico").write_bytes(encode_ico([white_imgs[s] for s in ICO_SIZES]))
    for name, white in [("stohs", False), ("stohs-white", True)]:
        (out_dir / f"{name}.svg").write_text(artwork(white), encoding="utf-8", newline="\n")

    if args.preview:
        build_preview_sheet(color_imgs, white_imgs, Path(args.preview))

    print(f"Generated Stohs brand icons in {out_dir}")


if __name__ == "__main__":
    main()
