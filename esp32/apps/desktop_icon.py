"""Add an opt-in desktop title and 32x32 PNG icon to an existing Eapp."""

import argparse
import pathlib
import struct
import unicodedata
import zlib

MAGIC = b"EAPPDESK"
MAX_FILE = 512 * 1024
MAX_ICON = 16 * 1024
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def validate_png(data: bytes) -> None:
    if len(data) > MAX_ICON or not data.startswith(PNG_SIGNATURE):
        raise ValueError("icon must be a PNG no larger than 16 KiB")
    offset = 8
    seen_header = False
    seen_data = False
    while offset < len(data):
        if offset + 12 > len(data):
            raise ValueError("truncated PNG chunk")
        length = int.from_bytes(data[offset:offset + 4], "big")
        end = offset + 12 + length
        if end > len(data):
            raise ValueError("truncated PNG chunk")
        kind = data[offset + 4:offset + 8]
        content = data[offset + 8:offset + 8 + length]
        crc = int.from_bytes(data[offset + 8 + length:end], "big")
        if zlib.crc32(kind + content) != crc:
            raise ValueError("invalid PNG checksum")
        if not seen_header:
            if kind != b"IHDR" or length != 13 or struct.unpack(">II", content[:8]) != (32, 32):
                raise ValueError("icon must be a 32x32 PNG")
            seen_header = True
        elif kind == b"IHDR":
            raise ValueError("duplicate PNG header")
        if kind == b"IDAT":
            seen_data = True
        if kind == b"IEND":
            if length != 0 or not seen_data or end != len(data):
                raise ValueError("invalid PNG end")
            return
        offset = end
    raise ValueError("PNG end missing")


def package(image: bytes, title: str, icon: bytes) -> bytes:
    if not image.startswith(b"\x7fELF"):
        raise ValueError("input must be an ELF Eapp")
    if len(image) >= 16 and image[-16:-8] == MAGIC:
        raise ValueError("input already has desktop metadata")
    name = title.encode("utf-8")
    if not name or len(name) > 64 or any(unicodedata.category(char) == "Cc" for char in title):
        raise ValueError("title must be 1-64 UTF-8 bytes without control characters")
    validate_png(icon)
    payload = struct.pack("<H", len(name)) + name + icon
    result = image + payload + MAGIC + struct.pack("<II", 1, len(payload))
    if len(result) > MAX_FILE:
        raise ValueError("Eapp with icon exceeds the 512 KiB file limit")
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=pathlib.Path, help="existing ELF .eapp")
    parser.add_argument("--name", required=True, help="desktop title")
    parser.add_argument("--icon", required=True, type=pathlib.Path, help="32x32 PNG")
    parser.add_argument("--output", required=True, type=pathlib.Path, help="new .eapp path")
    args = parser.parse_args()
    try:
        result = package(args.input.read_bytes(), args.name, args.icon.read_bytes())
        with args.output.open("xb") as output:
            output.write(result)
    except (OSError, ValueError) as error:
        parser.exit(1, f"desktop icon: {error}\n")
    print(f"Created {args.output} ({len(result)} bytes)")


if __name__ == "__main__":
    main()
