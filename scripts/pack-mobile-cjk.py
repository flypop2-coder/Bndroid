#!/usr/bin/env python3
"""Build the offline Bndroid CJK raster subset with freetype-py 2.5.1."""
import argparse
import hashlib
from pathlib import Path

import freetype

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "crates/bndr-ui/assets/alpine"
DIGEST = "3e7e5afaac2c6d872592d76abedac03a51c6f0fc42d11e311ff2816a6c368afe"
SIDE = 24


def raster(face, char):
    if not face.get_char_index(ord(char)):
        raise ValueError(f"Missing glyph for {char}")
    face.load_char(ord(char), freetype.FT_LOAD_RENDER | freetype.FT_LOAD_NO_HINTING
                   | freetype.FT_LOAD_NO_BITMAP)
    bitmap = face.glyph.bitmap
    data = bitmap.buffer
    x0 = (SIDE - bitmap.width) // 2
    y0 = max(0, min(SIDE - bitmap.rows, 20 - face.glyph.bitmap_top))
    if x0 < 0 or bitmap.rows > SIDE:
        raise ValueError(f"Oversize glyph for {char}")
    packed = bytearray(SIDE * SIDE // 4)
    for y in range(bitmap.rows):
        for x in range(bitmap.width):
            i = (y0 + y) * SIDE + x0 + x
            level = (data[y * bitmap.pitch + x] * 3 + 127) // 255
            packed[i // 4] |= level << ((i % 4) * 2)
    return bytes(packed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("font", type=Path, nargs="?", default=ROOT /
                        ".bndroid/runtime-inputs/framework/root/system/fonts/NotoSansCJK-Regular.ttc")
    font = parser.parse_args().font
    if hashlib.sha256(font.read_bytes()).hexdigest() != DIGEST:
        raise ValueError("Expected Android NotoSansCJK-Regular.ttc SHA-256 " + DIGEST)
    rows = [line.split("\t") for line in (ASSETS / "strings.tsv").read_text().splitlines()]
    glyphs = {}
    # Prefer SC for shared characters. Store a JP or KR override only when the bitmap differs.
    for column, index in [(1, 2), (2, 0), (3, 1)]:
        face = freetype.Face(str(font), index=index)
        face.set_pixel_sizes(0, 22)
        for char in sorted(set("".join(row[column] for row in rows))):
            if char.isascii():
                continue
            data = raster(face, char)
            key = ord(char)
            if glyphs.setdefault(key, data) != data:
                glyphs[key | column << 24] = data
    (ASSETS / "cjk.bin").write_bytes(b"".join(
        key.to_bytes(4, "little") + data for key, data in sorted(glyphs.items())))
    print(f"Packed {len(glyphs)} glyphs")


if __name__ == "__main__":
    main()
