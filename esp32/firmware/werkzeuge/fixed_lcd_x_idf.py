"""Prepare isolated ESP-IDF 5.5.5 overrides for the LCD-X framebuffer experiment."""

from pathlib import Path
import argparse
import filecmp
import shutil
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("idf", type=Path)
parser.add_argument("destination", type=Path)
parser.add_argument("--buffers", type=int, choices=(1, 2), default=2)
args = parser.parse_args()
idf = args.idf
requested = args.destination
reserved = args.buffers * 0x00200000
physical_start = 0x02000000 - reserved
heap_end = 0x48000000 + physical_start
virtual_start = 0x4BC00000
virtual_end = virtual_start + reserved


def layout(text):
    values = {
        "@RESERVED@": reserved,
        "@PHYSICAL_START@": physical_start,
        "@HEAP_END@": heap_end,
        "@GAP@": virtual_start - heap_end,
        "@VIRTUAL_END@": virtual_end,
    }
    for token, value in values.items():
        text = text.replace(token, f"0x{value:08x}")
    return text.replace("@BUFFERS@", str(args.buffers)).replace(
        "@BUFFER_LABEL@", "one" if args.buffers == 1 else "two"
    )


temporary = tempfile.TemporaryDirectory(prefix="lcd-x-idf-") if requested.exists() else None
dest = Path(temporary.name) / "components" if temporary else requested
for component in ("esp_psram", "esp_lcd"):
    shutil.copytree(idf / "components" / component, dest / component)


def replace_once(path, old, new):
    text = path.read_text(encoding="utf-8")
    if text.count(old) != 1:
        raise SystemExit(f"Expected one matching source fragment in {path}")
    path.write_text(text.replace(old, new), encoding="utf-8", newline="\n")


psram = dest / "esp_psram" / "system_layer" / "esp_psram.c"
replace_once(
    psram,
    """static void s_psram_mapping(uint32_t psram_available_size, uint32_t start_page)
{
    esp_err_t ret = ESP_FAIL;
""",
    layout("""static void s_psram_mapping(uint32_t psram_available_size, uint32_t start_page)
{
    esp_err_t ret = ESP_FAIL;
#if !CONFIG_IDF_TARGET_ESP32P4 || CONFIG_MMU_PAGE_SIZE != 0x10000 || CONFIG_SPIRAM_ENC_EXEMPT
#error Fixed LCD-X framebuffer layout requires ESP32-P4, 64 KiB MMU pages and no PSRAM encryption carve-out
#endif
    uint32_t physical_size = 0;
    if (esp_psram_impl_get_physical_size(&physical_size) != ESP_OK ||
        physical_size != 0x02000000 || start_page * MMU_PAGE_SIZE + psram_available_size != physical_size) {
        ESP_EARLY_LOGE(TAG, "fixed framebuffer: unexpected PSRAM layout");
        abort();
    }
    psram_available_size -= @RESERVED@;
"""),
)
replace_once(
    psram,
    """    total_mapped_size += size_to_map;

#if CONFIG_IDF_TARGET_ESP32S2
""",
    layout("""    total_mapped_size += size_to_map;
    const mmu_mem_caps_t fb_caps = MMU_MEM_CAP_READ | MMU_MEM_CAP_WRITE | MMU_MEM_CAP_8BIT | MMU_MEM_CAP_32BIT;
    const void *gap = NULL;
    const void *fb = NULL;
    if ((uintptr_t)v_start_8bit_aligned + size_to_map != @HEAP_END@ ||
        esp_mmu_map_reserve_block_with_caps(@GAP@, fb_caps, MMU_TARGET_PSRAM0, &gap) != ESP_OK ||
        (uintptr_t)gap != @HEAP_END@ ||
        esp_mmu_map_reserve_block_with_caps(@RESERVED@, fb_caps, MMU_TARGET_PSRAM0, &fb) != ESP_OK ||
        (uintptr_t)fb != 0x4bc00000) {
        ESP_EARLY_LOGE(TAG, "fixed framebuffer: unexpected virtual layout");
        abort();
    }
    uint32_t fb_mapped = 0;
    mmu_hal_map_region(1, MMU_TARGET_PSRAM0, (uintptr_t)fb, @PHYSICAL_START@, @RESERVED@, &fb_mapped);
    if (fb_mapped != @RESERVED@) {
        ESP_EARLY_LOGE(TAG, "fixed framebuffer: mapping failed");
        abort();
    }
    cache_bus_mask_t fb_bus = cache_ll_l1_get_bus(0, (uintptr_t)fb, fb_mapped);
    cache_ll_l1_enable_bus(0, fb_bus);
#if !CONFIG_ESP_SYSTEM_SINGLE_CORE_MODE
    fb_bus = cache_ll_l1_get_bus(1, (uintptr_t)fb, fb_mapped);
    cache_ll_l1_enable_bus(1, fb_bus);
#endif
    ESP_EARLY_LOGI(TAG, "fixed framebuffer virtual 0x4bc00000 physical offset @PHYSICAL_START@ size @RESERVED@");

#if CONFIG_IDF_TARGET_ESP32S2
"""),
)
replace_once(
    psram,
    """    if (((intptr_t)p >= s_psram_ctx.mapped_regions[PSRAM_MEM_8BIT_ALIGNED].vaddr_start""",
    layout("""    if ((uintptr_t)p >= 0x4bc00000 && (uintptr_t)p < @VIRTUAL_END@) {
        return true;
    }
    if (((intptr_t)p >= s_psram_ctx.mapped_regions[PSRAM_MEM_8BIT_ALIGNED].vaddr_start"""),
)

lcd = dest / "esp_lcd" / "dsi" / "esp_lcd_panel_dpi.c"
replace_once(
    lcd,
    """    for (int i = 0; i < num_fbs; i++) {
        uint8_t *frame_buffer = heap_caps_calloc(1, fb_size, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT | MALLOC_CAP_DMA);
        ESP_GOTO_ON_FALSE(frame_buffer, ESP_ERR_NO_MEM, err, TAG, "no memory for frame buffer");
""",
    layout("""    ESP_GOTO_ON_FALSE(num_fbs == @BUFFERS@ && fb_size == 2048000, ESP_ERR_INVALID_SIZE, err, TAG,
                      "fixed framebuffer requires @BUFFER_LABEL@ 800x1280 RGB565 buffers");
    for (int i = 0; i < num_fbs; i++) {
        uint8_t *frame_buffer = (uint8_t *)(0x4bc00000 + i * 0x00200000);
        memset(frame_buffer, 0, fb_size);
"""),
)
replace_once(
    lcd,
    """        if (dpi_panel->fbs[i]) {
            free(dpi_panel->fbs[i]);
        }
""",
    """        if (dpi_panel->fbs[i] && (uintptr_t)dpi_panel->fbs[i] != 0x4bc00000 &&
            (uintptr_t)dpi_panel->fbs[i] != 0x4be00000) {
            free(dpi_panel->fbs[i]);
        }
""",
)
replace_once(
    lcd,
    """        // the frame buffer address alignment is ensured by `heap_caps_calloc`
        // while the value of the fb_size may not be aligned to the cache line size
        // but that's not a problem because the `heap_caps_calloc` internally allocated a buffer whose size is aligned up to the cache line size
""",
    """        // The reserved slots are cache-line aligned and include padding.
""",
)
if temporary:
    for component in ("esp_psram", "esp_lcd"):
        expected = dest / component
        existing = requested / component
        expected_files = {p.relative_to(expected) for p in expected.rglob("*") if p.is_file()}
        existing_files = {p.relative_to(existing) for p in existing.rglob("*") if p.is_file()}
        if expected_files != existing_files or any(
            not filecmp.cmp(expected / p, existing / p, shallow=False) for p in expected_files
        ):
            raise SystemExit(f"Existing override differs from expected; refusing to overwrite {existing}")
    temporary.cleanup()
print(f"Prepared experimental ESP-IDF component overrides in {requested}")
