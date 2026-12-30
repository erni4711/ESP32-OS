/* Cache eines Bildspeichers, in den PPA und CPU zugleich schreiben.
 *
 * Der PPA-Treiber verwirft vor jedem Auftrag den Cache über alle Zeilen des
 * Ziels (ppa_srm.c, M2C) – bei einem gedrehten Bild über das ganze. Zeichnet
 * die CPU schon Schrift in fertige Teile, gingen deren Punkte verloren. Für
 * das Bild, das gerade entsteht, sorgt darum pipeline.rs selbst dafür: einmal
 * vor dem ersten Auftrag. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_cache.h"

esp_err_t __real_esp_cache_msync(void *addr, size_t size, int flags);

static volatile uintptr_t s_von, s_bis;

void esp32os_bild_cache_selbst(const void *von, size_t bytes)
{
    s_bis = 0;
    s_von = (uintptr_t)von;
    s_bis = (uintptr_t)von + bytes;
}

esp_err_t __wrap_esp_cache_msync(void *addr, size_t size, int flags)
{
    uintptr_t a = (uintptr_t)addr;
    if ((flags & ESP_CACHE_MSYNC_FLAG_DIR_M2C) && a >= s_von && a < s_bis) {
        return ESP_OK;
    }
    return __real_esp_cache_msync(addr, size, flags);
}
