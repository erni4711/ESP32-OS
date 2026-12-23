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


if __name__ == "__main__":
    unittest.main()
