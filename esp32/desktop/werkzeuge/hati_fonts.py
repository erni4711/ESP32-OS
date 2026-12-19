"""Generate HATi bitmap fonts from locally supplied font files."""

import argparse
import struct
from pathlib import Path

from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont


ROOT = Path(__file__).resolve().parents[1]
INTER_SIZES = (12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 64, 72, 80, 96)


def save_font(path, width, height, glyphs):
    with path.open("wb") as out:
        out.write(struct.pack("<8sHHI", b"HATIFNT1", width, height, len(glyphs)))
        for code, image in sorted(glyphs.items()):
            out.write(struct.pack("<I", code))
            for y in range(height):
                for x in range(0, width, 8):
                    out.write(bytes([sum(
                        (0x80 >> bit) for bit in range(8)
                        if x + bit < width and image.getpixel((x + bit, y)) >= 128
                    )]))


def generate_text(source, target):
    font = ImageFont.truetype(str(source), 13)
    with TTFont(source) as ttf:
        available = ttf.getBestCmap()
    wanted = set(range(0x20, 0x250)) | set(range(0x400, 0x530)) | set(range(0x2000, 0x2070)) | {0x20AC}
    glyphs = {}
    for code in sorted(wanted & available.keys()):
        image = Image.new("L", (8, 16))
        ImageDraw.Draw(image).text((0, 13), chr(code), font=font, fill=255, anchor="ls")
        glyphs[code] = image
    if not all(code in glyphs for code in (32, 63, 65, 97)):
        raise ValueError("Roboto font does not contain required ASCII glyphs")
    save_font(target, 8, 16, glyphs)
    return len(glyphs)


def generate_inter(source, target, size):
    font = ImageFont.truetype(str(source), size)
    with TTFont(source) as ttf:
        available = ttf.getBestCmap()
    wanted = set(range(0x20, 0x250)) | set(range(0x400, 0x530)) | set(range(0x2000, 0x2070)) | {0x20AC}
    codes = sorted(wanted & available.keys())
    if not all(code in codes for code in (32, 63, 65, 97)):
        raise ValueError("Inter font does not contain required ASCII glyphs")
    ascent, descent = font.getmetrics()
    records = bytearray()
    bitmaps = bytearray()
    for code in codes:
        character = chr(code)
        left, top, right, bottom = font.getbbox(character, anchor="ls")
        width, height = right - left, bottom - top
        advance = round(font.getlength(character))
        if not (0 <= width <= 255 and 0 <= height <= 255 and 0 <= advance <= 65535):
            raise ValueError(f"invalid glyph metrics for U+{code:04X}")
        image = Image.new("L", (width, height))
        if width and height:
            ImageDraw.Draw(image).text((-left, -top), character, font=font, fill=255, anchor="ls")
        pixels = image.tobytes()
        packed = bytearray()
        for i in range(0, len(pixels), 2):
            hi = (pixels[i] * 15 + 127) // 255
            lo = (pixels[i + 1] * 15 + 127) // 255 if i + 1 < len(pixels) else 0
            packed.append(hi << 4 | lo)
        records.extend(struct.pack("<IIHBBhhI", code, len(bitmaps), advance, width, height, left, ascent + top, 0))
        bitmaps.extend(packed)
    data = struct.pack("<8sHHI", b"HATIFNT2", size, ascent + descent, len(codes)) + records + bitmaps
    if len(data) > 1024 * 1024:
        raise ValueError(f"Inter font at {size}px exceeds the 1 MiB limit")
    target.write_bytes(data)
    return len(codes)


def generate_icons(source, target):
    font = ImageFont.truetype(str(source), 32)
    with TTFont(source) as ttf:
        cmap = ttf.getBestCmap()
    glyphs = {}
    for line in (ROOT / "daten" / "hati-icons.txt").read_text(encoding="utf-8").splitlines():
        _, code_hex, glyph_name = line.split()
        code = int(code_hex, 16)
        if cmap.get(code) != glyph_name:
            raise ValueError(f"{glyph_name} is not mapped to U+{code:04X} in {source}")
        if code in glyphs:
            continue
        image = Image.new("L", (32, 32))
        draw = ImageDraw.Draw(image)
        left, top, right, bottom = draw.textbbox((0, 0), chr(code), font=font)
        draw.text(((32 - right - left) // 2, (32 - bottom - top) // 2), chr(code), font=font, fill=255)
        glyphs[code] = image
    save_font(target, 32, 32, glyphs)
    return len(glyphs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--roboto", required=True, type=Path, help="Roboto Mono Regular TTF")
    parser.add_argument("--symbols", required=True, type=Path, help="Material Symbols Sharp SemiBold TTF")
    parser.add_argument("--inter", type=Path, help="Inter Regular TTF (generates native-size antialiased fonts)")
    parser.add_argument("--output", required=True, type=Path, help="Output directory (copy files to /daten/fonts)")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for filename, generate, source in (
        ("roboto-mono-16.hbf", generate_text, args.roboto),
        ("material-symbols-32.hbf", generate_icons, args.symbols),
    ):
        path = args.output / filename
        count = generate(source, path)
        print(f"{path}: {count} glyphs, {path.stat().st_size} bytes")
    if args.inter:
        for size in INTER_SIZES:
            path = args.output / f"inter-{size}.hbf"
            count = generate_inter(args.inter, path, size)
            print(f"{path}: {count} glyphs, {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
