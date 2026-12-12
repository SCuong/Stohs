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
    ink = "#fff" if white else "#000"
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 100 100">'
        f'<path fill="{ink}" fill-rule="evenodd" d="{path}"/></svg>\n'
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
    sheet = Image.new("RGBA", (800, 188), (24, 24, 27, 255))
    ImageDraw.Draw(sheet).rectangle([400, 0, 799, 187], fill=(243, 244, 247, 255))
    for offset, icons in [(0, white_imgs), (400, color_imgs)]:
        hero = icons[256].resize((128, 128), Image.Resampling.LANCZOS)
        sheet.alpha_composite(hero, (offset + 24, 30))
        x = offset + 174
        for size in [48, 32, 24, 20, 16]:
            sheet.alpha_composite(icons[size], (x, 94 - size // 2))
            x += size + 16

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
