import importlib.util
import pathlib
import struct
import unittest

root = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("desktop_icon", root / "apps" / "desktop_icon.py")
desktop_icon = importlib.util.module_from_spec(spec)
spec.loader.exec_module(desktop_icon)
ICON = (root / "desktop" / "daten" / "hati-icon.png").read_bytes()


class DesktopIconTest(unittest.TestCase):
    def test_packages_png_without_modifying_elf_prefix(self):
        image = b"\x7fELF executable"
        result = desktop_icon.package(image, "My App", ICON)
        self.assertTrue(result.startswith(image))
        self.assertEqual(result[-16:-8], b"EAPPDESK")
        version, length = struct.unpack("<II", result[-8:])
        self.assertEqual(version, 1)
        self.assertEqual(result[-16-length:-16], b"\x06\x00My App" + ICON)
        with self.assertRaises(ValueError):
            desktop_icon.package(result, "duplicate", ICON)

    def test_rejects_bad_names_icons_and_oversized_apps(self):
        for title in ("", "a" * 65, "bad\nname", "bad\u0085name"):
            with self.subTest(title=title), self.assertRaises(ValueError):
                desktop_icon.package(b"\x7fELF", title, ICON)
        for icon in (b"not PNG", ICON[:-1], ICON[:30] + b"\x00" + ICON[31:]):
            with self.assertRaises(ValueError):
                desktop_icon.package(b"\x7fELF", "Title", icon)
        with self.assertRaises(ValueError):
            desktop_icon.package(b"\x7fELF" + bytes(512 * 1024), "Title", ICON)

    def test_memory_only_package(self):
        image = b"\x7fELF memory"
        result = desktop_icon.package(image, heap_kb=1024, stack_kb=128)
        self.assertTrue(result.startswith(image))
        magic, version, heap, stack = struct.unpack(
            "<8sIII", result[len(image):]
        )
        self.assertEqual(magic, b"EAPPMEM\0")
        self.assertEqual((version, heap, stack), (1, 1024, 128))
        self.assertEqual(result[-20:], struct.pack("<8sIII", b"EAPPMEM\0", 1, 1024, 128))
        self.assertFalse(result.endswith(b"EAPPDESK"))

    def test_shortcut_package_preserves_existing_layout(self):
        image = b"\x7fELF executable"
        result = desktop_icon.package(
            image, "My App", ICON, heap_kb=2048, stack_kb=96
        )
        self.assertTrue(result.startswith(image + struct.pack(
            "<8sIII", b"EAPPMEM\0", 1, 2048, 96
        )))
        self.assertEqual(result[len(image):len(image) + 20],
                         struct.pack("<8sIII", b"EAPPMEM\0", 1, 2048, 96))
        self.assertEqual(result[-16:-8], b"EAPPDESK")
        version, length = struct.unpack("<II", result[-8:])
        self.assertEqual(version, 1)
        self.assertEqual(
            result[-16-length:-16],
            struct.pack("<H", len("My App".encode("utf-8"))) +
            "My App".encode("utf-8") + ICON,
        )

    def test_partial_memory_defaults(self):
        heap_only = desktop_icon.package(b"\x7fELF", heap_kb=768)
        _, _, heap, stack = struct.unpack("<8sIII", heap_only[-20:])
        self.assertEqual((heap, stack), (768, 64))

        stack_only = desktop_icon.package(b"\x7fELF", stack_kb=192)
        _, _, heap, stack = struct.unpack("<8sIII", stack_only[-20:])
        self.assertEqual((heap, stack), (512, 192))

    def test_rejects_invalid_memory_sizes_and_duplicate_tags(self):
        for kwargs in (
            {"heap_kb": 31},
            {"heap_kb": 8193},
            {"stack_kb": 15},
            {"stack_kb": 257},
            {"heap_kb": "512"},
        ):
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                desktop_icon.package(b"\x7fELF", **kwargs)

        memory = desktop_icon.package(b"\x7fELF", heap_kb=512)
        with self.assertRaises(ValueError):
            desktop_icon.package(memory, heap_kb=512)
        desktop = desktop_icon.package(b"\x7fELF", "Title", ICON)
        with self.assertRaises(ValueError):
            desktop_icon.package(desktop, stack_kb=64)

    def test_rejects_unknown_or_malformed_existing_tags(self):
        invalid_trailers = (
            struct.pack("<8sIII", b"EAPPMEM\0", 2, 512, 64),
            struct.pack("<8sIII", b"EAPPMEM\0", 1, 31, 64),
            struct.pack("<8sIII", b"EAPPMEM\0", 1, 512, 257),
        )
        for trailer in invalid_trailers:
            with self.subTest(trailer=trailer), self.assertRaises(ValueError):
                desktop_icon.package(b"\x7fELF" + trailer, heap_kb=512)

        for truncated in (
            b"EAPPMEM\0",
            b"EAPPMEM\0" + bytes(11),
        ):
            with self.subTest(truncated=truncated), self.assertRaises(ValueError):
                desktop_icon.package(b"\x7fELF" + truncated, stack_kb=64)

        malformed_desktop = b"\x7fELF" + b"EAPPDESK" + struct.pack("<II", 99, 0xffffffff)
        with self.assertRaises(ValueError):
            desktop_icon.package(malformed_desktop, heap_kb=512)

    def test_unchanged_legacy_behavior(self):
        image = b"\x7fELF executable"
        result = desktop_icon.package(image, "My App", ICON)
        name = "My App".encode("utf-8")
        payload = struct.pack("<H", len(name)) + name + ICON
        expected = image + payload + b"EAPPDESK" + struct.pack("<II", 1, len(payload))
        self.assertEqual(result, expected)


if __name__ == "__main__":
    unittest.main()
