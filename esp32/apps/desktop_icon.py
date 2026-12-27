"""Add opt-in memory reservations and/or a desktop title and 32x32 PNG icon to an existing Eapp."""

import argparse
import pathlib
import struct
import unicodedata
import zlib

MAGIC = b"EAPPDESK"
MAX_FILE = 512 * 1024
MAX_ICON = 16 * 1024
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

MEM_MAGIC = b"EAPPMEM\0"
MEM_FORMAT = "<8sIII"
MEM_TRAILER_SIZE = struct.calcsize(MEM_FORMAT)
MEM_VERSION = 1
DEFAULT_HEAP_KB = 512
DEFAULT_STACK_KB = 64
MIN_HEAP_KB = 32
MAX_HEAP_KB = 8192
MIN_STACK_KB = 16
MAX_STACK_KB = 256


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


def validate_heap_kb(heap_kb: int) -> int:
    if isinstance(heap_kb, bool) or not isinstance(heap_kb, int):
        raise ValueError("heap_kb must be an integer")
    if not MIN_HEAP_KB <= heap_kb <= MAX_HEAP_KB:
        raise ValueError(
            f"heap_kb must be between {MIN_HEAP_KB} and {MAX_HEAP_KB} KiB"
        )
    return heap_kb


def validate_stack_kb(stack_kb: int) -> int:
    if isinstance(stack_kb, bool) or not isinstance(stack_kb, int):
        raise ValueError("stack_kb must be an integer")
    if not MIN_STACK_KB <= stack_kb <= MAX_STACK_KB:
        raise ValueError(
            f"stack_kb must be between {MIN_STACK_KB} and {MAX_STACK_KB} KiB"
        )
    return stack_kb


def build_memory_trailer(heap_kb: int, stack_kb: int) -> bytes:
    return struct.pack(
        MEM_FORMAT,
        MEM_MAGIC,
        MEM_VERSION,
        validate_heap_kb(heap_kb),
        validate_stack_kb(stack_kb),
    )


def validate_memory_reservations(
    heap_kb: int | None = None,
    stack_kb: int | None = None,
) -> tuple[int, int]:
    return (
        validate_heap_kb(heap_kb if heap_kb is not None else DEFAULT_HEAP_KB),
        validate_stack_kb(stack_kb if stack_kb is not None else DEFAULT_STACK_KB),
    )


def has_memory_metadata(image: bytes) -> bool:
    if len(image) >= MEM_TRAILER_SIZE:
        if image[-MEM_TRAILER_SIZE:-MEM_TRAILER_SIZE + 8] == MEM_MAGIC:
            return True
    for trailer_length in range(8, MEM_TRAILER_SIZE):
        if len(image) >= trailer_length:
            start = len(image) - trailer_length
            if image[start:start + 8] == MEM_MAGIC:
                return True
    return False


def has_desktop_metadata(image: bytes) -> bool:
    if len(image) >= 16 and image[-16:-8] == MAGIC:
        return True
    return False


def is_tagged_eapp(image: bytes) -> bool:
    if has_memory_metadata(image):
        return True
    return has_desktop_metadata(image)


def package(
    image: bytes,
    title: str | None = None,
    icon: bytes | None = None,
    heap_kb: int | None = None,
    stack_kb: int | None = None,
) -> bytes:
    if not image.startswith(b"\x7fELF"):
        raise ValueError("input must be an ELF Eapp")
    if is_tagged_eapp(image):
        raise ValueError("input already has memory or desktop metadata")
    if (title is None) != (icon is None):
        raise ValueError("desktop name and icon must be provided together")
    if title is None and heap_kb is None and stack_kb is None:
        raise ValueError("no memory or desktop metadata specified")

    desktop_payload = b""
    if title is not None:
        name = title.encode("utf-8")
        if not name or len(name) > 64 or any(
            unicodedata.category(char) == "Cc" for char in title
        ):
            raise ValueError(
                "title must be 1-64 UTF-8 bytes without control characters"
            )
        validate_png(icon)
        desktop_payload = struct.pack("<H", len(name)) + name + icon

    result = image
    if heap_kb is not None or stack_kb is not None:
        resolved_heap, resolved_stack = validate_memory_reservations(
            heap_kb, stack_kb
        )
        result += build_memory_trailer(resolved_heap, resolved_stack)
    if title is not None:
        result += desktop_payload + MAGIC + struct.pack("<II", 1, len(desktop_payload))
    if len(result) > MAX_FILE:
        raise ValueError("packaged Eapp exceeds the 512 KiB file limit")
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=pathlib.Path, help="existing ELF .eapp")
    parser.add_argument("--name", help="desktop title")
    parser.add_argument("--icon", type=pathlib.Path, help="32x32 PNG")
    parser.add_argument("--heap-kb", type=int, help="heap reservation in KiB")
    parser.add_argument("--stack-kb", type=int, help="stack reservation in KiB")
    parser.add_argument("--output", required=True, type=pathlib.Path, help="new .eapp path")
    args = parser.parse_args()
    try:
        if (args.name is None) != (args.icon is None):
            raise ValueError("desktop name and icon must be provided together")
        if args.name is None and args.icon is None and args.heap_kb is None and args.stack_kb is None:
            raise ValueError("no memory or desktop metadata specified")
        icon = args.icon.read_bytes() if args.icon is not None else None
        result = package(
            args.input.read_bytes(),
            args.name,
            icon,
            args.heap_kb,
            args.stack_kb,
        )
        with args.output.open("xb") as output:
            output.write(result)
    except (OSError, ValueError) as error:
        parser.exit(1, f"desktop icon: {error}\n")
    print(f"Created {args.output} ({len(result)} bytes)")


if __name__ == "__main__":
    main()
