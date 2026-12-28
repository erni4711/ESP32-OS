"""Check the two-buffer IDF layout without ESP-IDF or a device."""

from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "werkzeuge" / "fixed_lcd_x_idf.py"
PSRAM = """static void s_psram_mapping(uint32_t psram_available_size, uint32_t start_page)
{
    esp_err_t ret = ESP_FAIL;
    total_mapped_size += size_to_map;

#if CONFIG_IDF_TARGET_ESP32S2
#endif
}
bool esp_ptr_external_ram(const void *p) {
    if (((intptr_t)p >= s_psram_ctx.mapped_regions[PSRAM_MEM_8BIT_ALIGNED].vaddr_start)) return true;
}
"""
LCD = """    for (int i = 0; i < num_fbs; i++) {
        uint8_t *frame_buffer = heap_caps_calloc(1, fb_size, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT | MALLOC_CAP_DMA);
        ESP_GOTO_ON_FALSE(frame_buffer, ESP_ERR_NO_MEM, err, TAG, "no memory for frame buffer");
    }
        if (dpi_panel->fbs[i]) {
            free(dpi_panel->fbs[i]);
        }
        // the frame buffer address alignment is ensured by `heap_caps_calloc`
        // while the value of the fb_size may not be aligned to the cache line size
        // but that's not a problem because the `heap_caps_calloc` internally allocated a buffer whose size is aligned up to the cache line size
"""


class FixedFramebufferTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="lcd-x-layout-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.idf = self.root / "idf"
        for component, filename, content in (
            ("esp_psram", "system_layer/esp_psram.c", PSRAM),
            ("esp_lcd", "dsi/esp_lcd_panel_dpi.c", LCD),
        ):
            file = self.idf / "components" / component / filename
            file.parent.mkdir(parents=True)
            file.write_text(content, encoding="utf-8")

    def generate(self, count, destination):
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.idf), str(destination), "--buffers", str(count)],
            capture_output=True, text=True, check=False,
        )

    def read_layout(self, count):
        destination = self.root / f"buffers-{count}"
        result = self.generate(count, destination)
        self.assertEqual(result.returncode, 0, result.stderr)
        psram = (destination / "esp_psram" / "system_layer" / "esp_psram.c").read_text(encoding="utf-8")
        lcd = (destination / "esp_lcd" / "dsi" / "esp_lcd_panel_dpi.c").read_text(encoding="utf-8")
        self.assertNotRegex(psram + lcd, r"@[A-Z_]+@")
        reserve = int(re.search(r"psram_available_size -= (0x[0-9a-f]+)", psram)[1], 16)
        heap_end = int(re.search(r"size_to_map != (0x[0-9a-f]+)", psram)[1], 16)
        physical, mapped = (
            int(value, 16) for value in re.search(
                r"mmu_hal_map_region\(1, MMU_TARGET_PSRAM0, \(uintptr_t\)fb, (0x[0-9a-f]+), (0x[0-9a-f]+)", psram
            ).groups()
        )
        gap = int(re.search(r"reserve_block_with_caps\((0x[0-9a-f]+), fb_caps, MMU_TARGET_PSRAM0, &gap", psram)[1], 16)
        virtual_end = int(re.search(r"\(uintptr_t\)p < (0x[0-9a-f]+)", psram)[1], 16)
        count_in_driver = int(re.search(r"num_fbs == (\d+)", lcd)[1])
        self.assertEqual(count_in_driver, count)
        self.assertEqual(mapped, reserve)
        self.assertEqual(physical + reserve, 32 * 1024 * 1024)
        self.assertEqual(heap_end, 0x48000000 + physical)
        self.assertEqual(heap_end + gap, 0x4BC00000)
        self.assertEqual(virtual_end - 0x4BC00000, reserve)
        for index in range(count_in_driver):
            slot_start = 0x4BC00000 + index * 2 * 1024 * 1024
            self.assertLessEqual(slot_start + 2048000, virtual_end)
        self.assertNotIn("heap_caps_calloc(", lcd)
        return reserve, heap_end

    def test_single_buffer_layout_is_rejected(self):
        destination = self.root / "buffers-1"
        result = self.generate(1, destination)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid choice", result.stderr)
        self.assertFalse(destination.exists())

    def test_dual_layout_is_repeatable_and_refuses_overwriting_modified_sources(self):
        self.read_layout(2)
        destination = self.root / "buffers-2"
        repeated = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.idf), str(destination)],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(repeated.returncode, 0, repeated.stderr)
        modified = destination / "esp_lcd" / "dsi" / "esp_lcd_panel_dpi.c"
        modified.write_text(modified.read_text() + "\n/* external change */\n")
        files = {path.relative_to(destination): path.read_bytes() for path in destination.rglob("*") if path.is_file()}
        conflicting = self.generate(2, destination)
        self.assertNotEqual(conflicting.returncode, 0)
        self.assertIn("refusing to overwrite", conflicting.stderr)
        self.assertEqual(
            files, {path.relative_to(destination): path.read_bytes() for path in destination.rglob("*") if path.is_file()}
        )


if __name__ == "__main__":
    unittest.main()
