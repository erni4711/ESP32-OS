"""Exercise build guards and checkout selection without building or changing drives."""

from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "bauen_flashen.ps1"
ISOLATE = SCRIPT.parent / "werkzeuge" / "isolated_netsurf.py"
POWERSHELL = shutil.which("pwsh") or shutil.which("powershell")


@unittest.skipUnless(POWERSHELL, "PowerShell is required")
class BuildWrapperTests(unittest.TestCase):
    def test_supported_profiles_keep_their_desktop_scale(self):
        command = (
            "$tokens = $null; $errors = $null; "
            f"$ast = [System.Management.Automation.Language.Parser]::ParseFile('{SCRIPT}', "
            "[ref]$tokens, [ref]$errors); "
            "if ($errors.Count) { throw $errors[0] }; "
            "$assignment = $ast.Find({ param($node) "
            "$node -is [System.Management.Automation.Language.AssignmentStatementAst] -and "
            "$node.Left.Extent.Text -eq '$env:ESP32OS_MASS' }, $true); "
            "& ([scriptblock]::Create($assignment.Extent.Text)); "
            'Write-Output "SCALE=$env:ESP32OS_MASS"'
        )
        for board, expected in (
            ("waveshare-lcd-x", "8"),
            ("waveshare", "8"),
            ("guition", "5"),
        ):
            with self.subTest(board=board):
                result = subprocess.run(
                    [POWERSHELL, "-NoProfile", "-NonInteractive", "-Command", f"$Board = '{board}'; " + command],
                    capture_output=True, text=True, check=False,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"SCALE={expected}", result.stdout)

    def run_prefix(self, revision, foreign=False, build_only=True, removed=None, option="", native=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            script = root / "esp32" / "firmware" / "build.ps1"
            script.parent.mkdir(parents=True)
            other = root / "other"
            other.mkdir()
            prefix = SCRIPT.read_text(encoding="utf-8-sig").split("$env:Path =", 1)[0]
            script.write_text(prefix + '\nWrite-Output "BUILD_REPO=$bauRepo"\n', encoding="utf-8-sig")
            mapped = other if foreign else root
            command = (
                (f"$env:{removed} = '0'; " if removed else "")
                + ("$env:LVGL_NATIVE_DIRECT = '1'; " if native else "")
                + "function subst { if ($args.Count) { throw 'Unexpected drive mutation' }; "
                f"'O:\\: => {mapped}' }}; "
                f"& '{script}' -Board waveshare-lcd-x -ChipRevision {revision} "
                "-Nur esp32os -HatiPreview -NativeApps "
                "-FixedFramebuffers "
                + ("-NurBauen " if build_only else "")
                + ("-HatiLayout12M -HatiEapps " if native else "")
                + option
            )
            result = subprocess.run(
                [POWERSHELL, "-NoProfile", "-NonInteractive", "-Command", command],
                capture_output=True, text=True, check=False,
            )
            return result, str(root)

    def test_fixed_framebuffers_accept_both_chip_profiles(self):
        for revision in ("rev1_3", "rev3_x"):
            with self.subTest(revision=revision):
                result, root = self.run_prefix(revision)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"BUILD_REPO={root}", result.stdout)

    def test_foreign_drive_uses_current_checkout_without_remapping(self):
        result, root = self.run_prefix("rev1_3", foreign=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"BUILD_REPO={root}", result.stdout)

    def test_fixed_framebuffers_still_reject_flashing(self):
        result, _ = self.run_prefix("rev3_x", build_only=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("FixedFramebuffers requires", result.stderr)

    def test_removed_display_environment_options_fail_explicitly(self):
        for option in (
            "ESP32OS_NATIVE_LCD_X", "ESP32OS_DIRECT_LCD_X", "ESP32OS_BUFFERLOS_LCD_X",
            "ESP32OS_HATI_SINGLE_FRAME", "ESP32OS_ATOMIC_FRAMEBUFFERS", "ESP32OS_BUFFERLOS_TRACE",
        ):
            with self.subTest(option=option):
                result, _ = self.run_prefix("rev1_3", removed=option)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f"{option} has been removed", result.stderr)

    def test_removed_display_switches_are_not_accepted(self):
        for option in ("-BufferlessLcdX", "-HatiSingleFramebuffer"):
            with self.subTest(option=option):
                result, _ = self.run_prefix("rev1_3", option=option)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(option[1:], result.stderr)

    def test_native_lvgl_accepts_both_chip_profiles(self):
        for revision in ("rev1_3", "rev3_x"):
            with self.subTest(revision=revision):
                result, root = self.run_prefix(revision, native=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"BUILD_REPO={root}", result.stdout)


class IsolatedSourceTests(unittest.TestCase):
    def test_valid_relative_resources_are_copied_and_broken_links_are_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "shared" / "3.11"
            source.mkdir(parents=True)
            (source / ".fertig").write_text("prepared")
            resource = source / "resources" / "style.css"
            resource.parent.mkdir()
            resource.write_text("body {}")
            linked = source / "frontend" / "style.css"
            linked.parent.mkdir()
            try:
                linked.symlink_to("../resources/style.css")
                (linked.parent / "missing.css").symlink_to("../resources/missing.css")
            except OSError as error:
                if getattr(error, "winerror", None) != 1314:
                    raise
                self.skipTest("Windows symlink creation requires developer mode")
            for name in ("zlib-1.4", "quickjs-0.18.0"):
                (source.parent / name).mkdir()
            destination = root / "private"
            result = subprocess.run(
                [sys.executable, str(ISOLATE), str(source), str(destination)],
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            copied = destination / "3.11" / "frontend" / "style.css"
            self.assertEqual(copied.read_text(), "body {}")
            self.assertFalse(copied.is_symlink())
            self.assertIn("Skipping unavailable upstream symlink", result.stdout)

    def test_generated_metadata_is_private_and_mismatched_sources_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "shared" / "3.11"
            source.mkdir(parents=True)
            (source / ".fertig").write_text("prepared")
            metadata = source / "erzeugt" / "netsurf_quellen.cmake"
            metadata.parent.mkdir()
            metadata.write_text("other checkout")
            for name in ("zlib-1.4", "quickjs-0.18.0"):
                (source.parent / name).mkdir()
            destination = root / "private"
            command = [sys.executable, str(ISOLATE), str(source), str(destination)]
            result = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            private_metadata = destination / "3.11" / "erzeugt" / metadata.name
            private_metadata.write_text("current checkout")
            self.assertEqual(metadata.read_text(), "other checkout")
            repeated = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(repeated.returncode, 0, repeated.stderr)
            self.assertEqual(private_metadata.read_text(), "current checkout")
            (source / ".fertig").write_text("different preparation")
            conflicting = subprocess.run(command, capture_output=True, text=True)
            self.assertNotEqual(conflicting.returncode, 0)
            self.assertIn("differ or are incomplete", conflicting.stderr)
            self.assertEqual(private_metadata.read_text(), "current checkout")


if __name__ == "__main__":
    unittest.main()
