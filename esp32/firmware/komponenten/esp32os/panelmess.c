// Messung (nur im Testprogramm `panelmess`): Wie viel schaffen PSRAM, PPA,
// DMA und beide Kerne, während die Anzeige läuft? Alle Zeiten gelten für ein
// volles Bild in der nativen Auflösung (RGB565).
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "driver/ppa.h"
#include "esp_async_memcpy.h"
#include "esp_cache.h"
#include "hal/axi_icm_ll.h"
#include "hal/cache_ll.h"
#include "soc/mipi_dsi_bridge_struct.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"

static const char *TAG = "PANELMESS";
#define C2M (ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED)

// 16 Byte je Befehl (PIE); n durch 64 teilbar, alles 16-Byte-ausgerichtet
static void IRAM_ATTR pie_kopie(void *z_, const void *q_, size_t n)
{
    register void *z asm("a0") = z_;
    register const void *q asm("a1") = q_;
    size_t k = n / 64;
    if (!k) return;
    asm volatile(
        "1:\n"
        "esp.vld.128.ip q0, %[q], 16\n esp.vld.128.ip q1, %[q], 16\n"
        "esp.vld.128.ip q2, %[q], 16\n esp.vld.128.ip q3, %[q], 16\n"
        "esp.vst.128.ip q0, %[z], 16\n esp.vst.128.ip q1, %[z], 16\n"
        "esp.vst.128.ip q2, %[z], 16\n esp.vst.128.ip q3, %[z], 16\n"
        "addi %[k], %[k], -1\n bnez %[k], 1b\n"
        : [q] "+r"(q), [z] "+r"(z), [k] "+r"(k) : : "memory");
}

static uint32_t IRAM_ATTR pie_lesen(const void *q_, size_t n)
{
    register const void *q asm("a0") = q_;
    size_t k = n / 64;
    asm volatile(
        "1:\n"
        "esp.vld.128.ip q0, %[q], 16\n esp.vld.128.ip q1, %[q], 16\n"
        "esp.vld.128.ip q2, %[q], 16\n esp.vld.128.ip q3, %[q], 16\n"
        "addi %[k], %[k], -1\n bnez %[k], 1b\n"
        : [q] "+r"(q), [k] "+r"(k) : : "memory");
    return (uint32_t)(uintptr_t)q;
}

// ein Block 8 × 8 Pixel um 90° gedreht: Quelle bq Bytes je Zeile, Ziel bz
// (PIE kennt nur die Register x8–x15 und x24–x31)
static inline __attribute__((always_inline)) void pie_drehen8(uint8_t *z_, int bz_, const uint8_t *q_, int bq_)
{
    register uint8_t *z asm("a0") = z_;
    register int bz asm("a1") = bz_;
    register const uint8_t *q asm("a2") = q_;
    register int bq asm("a3") = bq_;
    asm volatile(
        "esp.vld.128.xp q0, %[q], %[bq]\n esp.vld.128.xp q1, %[q], %[bq]\n"
        "esp.vld.128.xp q2, %[q], %[bq]\n esp.vld.128.xp q3, %[q], %[bq]\n"
        "esp.vld.128.xp q4, %[q], %[bq]\n esp.vld.128.xp q5, %[q], %[bq]\n"
        "esp.vld.128.xp q6, %[q], %[bq]\n esp.vld.128.xp q7, %[q], %[bq]\n"
        "esp.vzip.16 q0, q4\n esp.vzip.16 q1, q5\n esp.vzip.16 q2, q6\n esp.vzip.16 q3, q7\n"
        "esp.vzip.16 q0, q2\n esp.vzip.16 q1, q3\n esp.vzip.16 q4, q6\n esp.vzip.16 q5, q7\n"
        "esp.vzip.16 q0, q1\n esp.vzip.16 q2, q3\n esp.vzip.16 q4, q5\n esp.vzip.16 q6, q7\n"
        "esp.vst.128.xp q0, %[z], %[bz]\n esp.vst.128.xp q1, %[z], %[bz]\n"
        "esp.vst.128.xp q2, %[z], %[bz]\n esp.vst.128.xp q3, %[z], %[bz]\n"
        "esp.vst.128.xp q4, %[z], %[bz]\n esp.vst.128.xp q5, %[z], %[bz]\n"
        "esp.vst.128.xp q6, %[z], %[bz]\n esp.vst.128.xp q7, %[z], %[bz]\n"
        : [q] "+r"(q), [z] "+r"(z) : [bq] "r"(bq), [bz] "r"(bz) : "memory");
}

typedef struct { int art; uint8_t *z, *q; int w, h, teil; SemaphoreHandle_t fertig; } auftrag_t;

static void arbeit(const auftrag_t *a)
{
    const size_t halb = (size_t)a->w * a->h; // Bytes je Hälfte (2 Byte je Pixel)
    uint8_t *z = a->z + a->teil * halb;
    const uint8_t *q = a->q + a->teil * halb;
    switch (a->art) {
    case 0: memcpy(z, q, halb); break;
    case 1: pie_kopie(z, q, halb); break;
    case 2: pie_lesen(q, halb); break;
    case 3: memset(z, 0x5a, halb); break;
    case 4: { // drehen: Quelle h breit und w hoch → Ziel w breit und h hoch
        const int bq = a->h * 2, bz = a->w * 2;
        const int von = a->teil * (a->w / 16) * 8, bis = a->teil ? a->w : (a->w / 16) * 8;
        for (int y = von; y < bis; y += 8)
            for (int x = 0; x < a->h; x += 8)
                pie_drehen8(a->z + (size_t)(a->h - 8 - x) * bz + y * 2, bz, a->q + (size_t)y * bq + x * 2, bq);
        break; }
    }
}
static void faden(void *p) { auftrag_t *a = p; arbeit(a); xSemaphoreGive(a->fertig); vTaskDelete(NULL); }

static void cpu_fall(const char *name, int art, uint8_t *z, uint8_t *q, int w, int h, int kerne)
{
    const size_t n = (size_t)w * h * 2;
    int64_t best = INT64_MAX, schlecht = 0;
    for (int r = 0; r < 4; r++) {
        auftrag_t a = { art, z, q, w, h, 0, NULL }, b = { art, z, q, w, h, 1, xSemaphoreCreateBinary() };
        int64_t t = esp_timer_get_time();
        if (kerne == 2) { xTaskCreatePinnedToCore(faden, "mess", 4096, &b, 20, NULL, !xPortGetCoreID()); arbeit(&a); xSemaphoreTake(b.fertig, portMAX_DELAY); }
        else { arbeit(&a); b.fertig ? arbeit(&b) : (void)0; }
        if (art != 2) esp_cache_msync(z, n, C2M);
        t = esp_timer_get_time() - t;
        vSemaphoreDelete(b.fertig);
        if (r && t < best) best = t;
        if (r && t > schlecht) schlecht = t;
    }
    ESP_LOGW(TAG, "%-30s %d Kern(e): %6.2f ms je Bild (bis %6.2f), %4.0f MB/s", name, kerne, best / 1000.0, schlecht / 1000.0, n / (double)best);
}

static bool dma_fertig(async_memcpy_handle_t h, async_memcpy_event_t *e, void *s) { BaseType_t w = 0; xSemaphoreGiveFromISR((SemaphoreHandle_t)s, &w); return w; }

// ---- zweiter Teil: DMA mit internem RAM, Vorausladen des L2-Caches
#include "esp_async_fbcpy.h"
#include "esp32p4/rom/cache.h"

static bool fb_fertig(esp_async_fbcpy_handle_t h, esp_async_fbcpy_event_data_t *e, void *s) { BaseType_t w = 0; xSemaphoreGiveFromISR((SemaphoreHandle_t)s, &w); return w; }

static void axi(async_memcpy_handle_t mh, SemaphoreHandle_t s, const char *name, uint8_t *z, uint8_t *q, size_t n, size_t stueck, bool zf, bool qf)
{
    int64_t t = esp_timer_get_time(); esp_err_t e = ESP_OK; bool ok = true;
    for (size_t i = 0; i < n && e == ESP_OK && ok; i += stueck) {
        e = esp_async_memcpy(mh, zf ? z : z + i, qf ? q : q + i, stueck, dma_fertig, s);
        if (e == ESP_OK) ok = xSemaphoreTake(s, pdMS_TO_TICKS(200));
    }
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "AXI-DMA %-14s je %5u B: %6.2f ms je Bild, %4.0f MB/s (%s%s)", name, (unsigned)stueck, t / 1000.0, n / (double)t, esp_err_to_name(e), ok ? "" : ", hing");
}

// Punkte eines vollen Bilds (Teilbilder werden darauf hochgerechnet)
static double BILD = 1;
static void zweid(esp_async_fbcpy_handle_t mh, SemaphoreHandle_t s, const char *name, void *z, int zb, int zh, void *q, int qb, int qh, int w, int h, int kb, int kh, bool zf, bool qf)
{
    int64_t t = esp_timer_get_time(); esp_err_t e = ESP_OK; bool ok = true;
    for (int y = 0; y + kh <= h && ok && e == ESP_OK; y += kh)
        for (int x = 0; x + kb <= w && ok && e == ESP_OK; x += kb) {
            esp_async_fbcpy_trans_desc_t d = { .src_buffer = q, .dst_buffer = z, .src_buffer_size_x = qb, .src_buffer_size_y = qh, .dst_buffer_size_x = zb, .dst_buffer_size_y = zh,
                .src_offset_x = qf ? 0 : x, .src_offset_y = qf ? 0 : y, .dst_offset_x = zf ? 0 : x, .dst_offset_y = zf ? 0 : y, .copy_size_x = kb, .copy_size_y = kh,
                .pixel_format_unique_id = { .color_space = COLOR_SPACE_RGB, .pixel_format = COLOR_PIXEL_RGB565 } };
            e = esp_async_fbcpy(mh, &d, fb_fertig, s);
            if (e == ESP_OK) ok = xSemaphoreTake(s, pdMS_TO_TICKS(200));
        }
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "2D-DMA %-16s %3dx%3d: %6.2f ms je Bild, %4.0f MB/s (%s%s)", name, kb, kh, t / 1000.0 * (BILD / (double)(w * h)), w * h * 2.0 / t, esp_err_to_name(e), ok ? "" : ", hing");
}

static void zweiter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    const size_t n = (size_t)w * h * 2;
    uint8_t *i1 = heap_caps_aligned_alloc(128, 32768, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA), *i2 = heap_caps_aligned_alloc(128, 32768, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    if (!i1 || !i2) { ESP_LOGE(TAG, "kein interner RAM"); return; }
    memset(i1, 1, 32768); memset(i2, 2, 32768);
    SemaphoreHandle_t s = xSemaphoreCreateBinary();
    async_memcpy_config_t mc = ASYNC_MEMCPY_DEFAULT_CONFIG();
    mc.backlog = 4; mc.dma_burst_size = 128;
    async_memcpy_handle_t mh = NULL;
    if (esp_async_memcpy_install_gdma_axi(&mc, &mh) == ESP_OK) {
        axi(mh, s, "PSRAM-PSRAM", z, q, n / 32768 * 32768, 32768, false, false);
        axi(mh, s, "PSRAM-PSRAM", z, q, n / 131072 * 131072, 131072, false, false);
        axi(mh, s, "PSRAM-intern", i1, q, n / 32768 * 32768, 32768, true, false);
        axi(mh, s, "PSRAM-intern", i1, q, n / 32768 * 32768, 8192, true, false);
        axi(mh, s, "intern-PSRAM", z, i1, n / 32768 * 32768, 32768, false, true);
        axi(mh, s, "intern-PSRAM", z, i1, n / 32768 * 32768, 8192, false, true);
        esp_async_memcpy_uninstall(mh);
    }
    esp_async_fbcpy_handle_t fh = NULL; esp_async_fbcpy_config_t fc = {};
    s = xSemaphoreCreateBinary();
    if (esp_async_fbcpy_install(&fc, &fh) == ESP_OK) {
        zweid(fh, s, "PSRAM-PSRAM", z, w, h, q, w, h, w, h, w, h, false, false);
        zweid(fh, s, "PSRAM-PSRAM", z, w, h, q, w, h, w, h, w, 64, false, false);
        zweid(fh, s, "PSRAM-intern", i1, 64, 64, q, w, h, w, h, 64, 64, true, false);
        zweid(fh, s, "PSRAM-intern", i1, 128, 64, q, w, h, w, h, 128, 64, true, false);
        zweid(fh, s, "intern-PSRAM", z, w, h, i1, 64, 64, w, h, 64, 64, false, true);
        zweid(fh, s, "intern-PSRAM", z, w, h, i1, 128, 64, w, h, 128, 64, false, true);
        esp_async_fbcpy_uninstall(fh);
    }
    int64_t t = esp_timer_get_time();
    for (int k = 0; k < w * h / 4096; k++)
        for (int y = 0; y < 64; y += 8) for (int x = 0; x < 64; x += 8) pie_drehen8(i2 + (56 - x) * 128 + y * 2, 128, i1 + y * 128 + x * 2, 128);
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "drehen intern-intern 64x64 (PIE): %.2f ms je Bild, %.0f MB/s", t / 1000.0, n / (double)t);
    t = esp_timer_get_time();
    for (size_t k = 0; k < n; k += 32768) pie_kopie(i2, i1, 32768);
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "kopieren intern-intern (PIE): %.2f ms je Bild, %.0f MB/s", t / 1000.0, n / (double)t);
    // L2-Cache lädt fortlaufend voraus
    for (int gross = 0; gross < 3; gross++) {
        struct l1_dcache_l2_autoload_config a = { .gid = 0, .order = 0, .trigger = gross, .ena0 = 1, .addr0 = (uint32_t)q, .size0 = n };
        Cache_Config_L2_Cache_Autoload(&a);
        Cache_Enable_L2_Cache_Autoload();
        ESP_LOGW(TAG, "L2 lädt voraus (Auslöser %d):", gross);
        cpu_fall("lesen (PIE)", 2, z, q, w, h, 1);
        cpu_fall("kopieren (PIE)", 1, z, q, w, h, 1);
        cpu_fall("drehen 8x8 (PIE)", 4, z, q, w, h, 1);
        Cache_Disable_L2_Cache_Autoload();
    }
    // Vorausladen von Hand: 32 KB anstossen, dann lesen
    t = esp_timer_get_time();
    for (size_t k = 0; k + 32768 <= n; k += 32768) {
        Cache_Start_L2_Cache_Preload((uint32_t)q + k, 32768, 0);
        pie_lesen(q + k, 32768);
        while (!Cache_L2_Cache_Preload_Done()) {}
        Cache_End_L2_Cache_Preload(0);
    }
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "lesen mit angestossenem Vorausladen: %.2f ms je Bild, %.0f MB/s", t / 1000.0, n / (double)t);
    free(i1); free(i2);
}

// ---- dritter Teil: der Weg der Kacheln (holen, drehen, bringen), beides
// gleichzeitig. (Längere Zugriffe der Anzeige – 1024 statt 128 Byte – haben
// am 24.12. keinen messbaren Unterschied gemacht.)
int esp32os_kacheln_start(void);
bool esp32os_kachel_warten(int i);
int esp32os_kachel_senden(int i, const uint16_t *q, int qb, int qh, int qx, int qy, uint16_t *z, int zb, int zh, int zx, int zy, int b, int h, bool cache);
void esp32os_kachel_drehen(const uint16_t *q_, int qb, uint16_t *z_, int b, int h, bool um);

// Fensterbild (quer, h × w) über internen RAM gedreht in den Bildspeicher
// (w × h): art 0 = CPU liest, 1 = DMA holt. Puffer: je zwei ein und aus.
static void kachelweg(const char *name, int art, int bank, uint16_t *z, const uint16_t *q, int w, int h, int kb, int kh, int teil, int teile)
{
    const int kn = kb * kh * 2;
    uint16_t *e[2], *a[2];
    for (int i = 0; i < 2; i++) {
        e[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
        a[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
        if (!e[i] || !a[i]) { ESP_LOGE(TAG, "kein interner RAM"); return; }
    }
    const int qb = h, qh = w, nx = qb / kb, ny = qh / kh, n = nx * ny;
    int64_t t = esp_timer_get_time();
    const int hol = bank * 2, bring = bank * 2 + 1;
    if (art == 1) esp32os_kachel_senden(hol, q, qb, qh, (teil % nx) * kb, (teil / nx) * kh, e[0], kb, kh, 0, 0, kb, kh, false);
    int k = 0;
    for (int i = teil; i < n; i += teile, k ^= 1) {
        const int x = (i % nx) * kb, y = (i / nx) * kh, j = i + teile;
        if (art == 1) {
            esp32os_kachel_warten(hol);
            if (j < n) esp32os_kachel_senden(hol, q, qb, qh, (j % nx) * kb, (j / nx) * kh, e[k ^ 1], kb, kh, 0, 0, kb, kh, false);
            esp_cache_msync(e[k], kn, ESP_CACHE_MSYNC_FLAG_DIR_M2C);
        } else for (int r = 0; r < kh; r++) pie_kopie(e[k] + r * kb, q + (size_t)(y + r) * qb + x, kb * 2);
        esp32os_kachel_drehen(e[k], kb, a[k], kb, kh, false);
        esp32os_kachel_warten(bring);
        esp32os_kachel_senden(bring, a[k], kh, kb, 0, 0, z, w, h, y, h - x - kb, kh, kb, true);
    }
    esp32os_kachel_warten(bring);
    t = esp_timer_get_time() - t;
    if (name) ESP_LOGW(TAG, "  Kacheln %3dx%2d %-22s: %6.2f ms je Bild", kb, kh, name, t / 1000.0);
    for (int i = 0; i < 2; i++) { free(e[i]); free(a[i]); }
}
typedef struct { uint16_t *z; const uint16_t *q; int w, h, kb, kh; SemaphoreHandle_t s; } zwei_t;
static void zweiter_kern(void *p) { zwei_t *a = p; kachelweg(NULL, 0, 1, a->z, a->q, a->w, a->h, a->kb, a->kh, 1, 2); xSemaphoreGive(a->s); vTaskDelete(NULL); }

static void dritter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    if (esp32os_kacheln_start()) { ESP_LOGE(TAG, "keine 2D-DMA"); return; }
    const int kb = w > 600 ? 128 : 80, kh = w > 600 ? 64 : 40;
    {
        cpu_fall("lesen (PIE)", 2, z, q, w, h, 1);
        cpu_fall("lesen (PIE)", 2, z, q, w, h, 2);
        kachelweg("CPU, 1 Kern", 0, 0, (uint16_t *)z, (uint16_t *)q, w, h, kb, kh, 0, 1);
        zwei_t b = { (uint16_t *)z, (uint16_t *)q, w, h, kb, kh, xSemaphoreCreateBinary() };
        int64_t t = esp_timer_get_time();
        xTaskCreatePinnedToCore(zweiter_kern, "mess", 4096, &b, 20, NULL, !xPortGetCoreID());
        kachelweg(NULL, 0, 0, (uint16_t *)z, (uint16_t *)q, w, h, kb, kh, 0, 2);
        xSemaphoreTake(b.s, portMAX_DELAY);
        ESP_LOGW(TAG, "  Kacheln %3dx%2d %-22s: %6.2f ms je Bild", kb, kh, "CPU, 2 Kerne", (esp_timer_get_time() - t) / 1000.0);
        vSemaphoreDelete(b.s);
        kachelweg("DMA holt", 1, 0, (uint16_t *)z, (uint16_t *)q, w, h, kb, kh, 0, 1);
        if (kb == 128) kachelweg("DMA holt", 1, 0, (uint16_t *)z, (uint16_t *)q, w, h, 256, 40, 0, 1);
    }
}

// ---- vierter Teil: welche Form der Kacheln, welcher DMA-Baustein?
#include "esp_private/dw_gdma.h"

static bool dw_fertig(dw_gdma_channel_handle_t c, const dw_gdma_trans_done_event_data_t *e, void *u) { BaseType_t w = 0; xSemaphoreGiveFromISR((SemaphoreHandle_t)u, &w); return w; }

// Kachel b × h Punkte holen (liste: je Zeile ein Eintrag) oder bringen
static void dw_messen(uint8_t *ps, uint8_t *in, int bildb, int bildh, int b, int h, int stoss, bool holen)
{
    dw_gdma_channel_alloc_config_t c = {
        .src = { .block_transfer_type = DW_GDMA_BLOCK_TRANSFER_LIST, .role = DW_GDMA_ROLE_MEM, .handshake_type = DW_GDMA_HANDSHAKE_SW, .num_outstanding_requests = 8 },
        .dst = { .block_transfer_type = DW_GDMA_BLOCK_TRANSFER_LIST, .role = DW_GDMA_ROLE_MEM, .handshake_type = DW_GDMA_HANDSHAKE_SW, .num_outstanding_requests = 8 },
        .flow_controller = DW_GDMA_FLOW_CTRL_SELF, .chan_priority = 0 };
    dw_gdma_channel_handle_t k = NULL; dw_gdma_link_list_handle_t l = NULL;
    dw_gdma_link_list_config_t lc = { .num_items = h, .link_type = DW_GDMA_LINKED_LIST_TYPE_SINGLY };
    SemaphoreHandle_t s = xSemaphoreCreateBinary();
    esp_err_t e = dw_gdma_new_channel(&c, &k);
    if (e == ESP_OK) e = dw_gdma_new_link_list(&lc, &l);
    dw_gdma_event_callbacks_t cb = { .on_full_trans_done = dw_fertig };
    if (e == ESP_OK) e = dw_gdma_channel_register_event_callbacks(k, &cb, s);
    if (e != ESP_OK) { ESP_LOGE(TAG, "DW-GDMA: %s", esp_err_to_name(e)); return; }
    int64_t t = esp_timer_get_time(); bool ok = true; int n = 0;
    for (int y = 0; y + h <= bildh && ok; y += h) for (int x = 0; x + b <= bildb && ok; x += b, n++) {
        for (int r = 0; r < h; r++) {
            uint32_t a = (uint32_t)ps + ((y + r) * bildb + x) * 2, i = (uint32_t)in + r * b * 2;
            dw_gdma_block_transfer_config_t bt = {
                .src = { .addr = holen ? a : i, .width = DW_GDMA_TRANS_WIDTH_64, .burst_mode = DW_GDMA_BURST_MODE_INCREMENT, .burst_items = DW_GDMA_BURST_ITEMS_512, .burst_len = stoss },
                .dst = { .addr = holen ? i : a, .width = DW_GDMA_TRANS_WIDTH_64, .burst_mode = DW_GDMA_BURST_MODE_INCREMENT, .burst_items = DW_GDMA_BURST_ITEMS_512, .burst_len = stoss },
                .size = b / 4 };
            dw_gdma_lli_handle_t it = dw_gdma_link_list_get_item(l, r);
            dw_gdma_lli_config_transfer(it, &bt);
            dw_gdma_block_markers_t m = { .is_valid = true, .is_last = r == h - 1 };
            dw_gdma_lli_set_block_markers(it, m);
        }
        dw_gdma_channel_use_link_list(k, l);
        dw_gdma_channel_enable_ctrl(k, true);
        ok = xSemaphoreTake(s, pdMS_TO_TICKS(200));
    }
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "  DW-GDMA %s %4dx%3d, je %4d B: %6.2f ms je Bild%s", holen ? "holt  " : "bringt", b, h, stoss * 8, t / 1000.0, ok ? "" : " (hing)");
    dw_gdma_channel_enable_ctrl(k, false);
    dw_gdma_del_channel(k); dw_gdma_del_link_list(l); vSemaphoreDelete(s);
}

static void vierter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    uint8_t *in = heap_caps_aligned_alloc(128, 65536, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    if (!in) { ESP_LOGE(TAG, "kein interner RAM"); return; }
    memset(in, 7, 65536);
    const short F[][2] = { { 32, 64 }, { 64, 64 }, { 128, 64 }, { 256, 64 }, { 512, 32 }, { 640, 16 }, { 64, 128 }, { 64, 256 }, { 128, 128 }, { 256, 128 } };
    esp_async_fbcpy_handle_t fh = NULL; esp_async_fbcpy_config_t fc = {};
    SemaphoreHandle_t s = xSemaphoreCreateBinary();
    if (esp_async_fbcpy_install(&fc, &fh) == ESP_OK) {
        for (int i = 0; i < sizeof F / sizeof *F; i++) {
            const int b = F[i][0], r = F[i][1];
            // auf ganze Bilder umgerechnet
            zweid(fh, s, "holt", in, b, r, q, h, w, h / b * b, w / r * r, b, r, true, false);
            if (b <= w) zweid(fh, s, "bringt", z, w, h, in, b, r, w / b * b, h / r * r, b, r, false, true);
        }
        esp_async_fbcpy_uninstall(fh);
    }
    dw_messen(q, in, h, w, 128, 64, 16, true);
    dw_messen(q, in, h, w, 128, 64, 32, true);
    dw_messen(q, in, h, w, 256, 64, 16, true);
    dw_messen(q, in, h, w, 256, 64, 64, true);
    dw_messen(z, in, w, h, 128, 64, 16, false);
    dw_messen(z, in, w, h, 128, 64, 32, false);
    dw_messen(z, in, w, h, 64, 128, 16, false);
    free(in); vSemaphoreDelete(s);
    ESP_LOGW(TAG, "Formen (CPU gegen DMA):");
    const short K[][2] = { { 128, 32 }, { 128, 64 }, { 128, 128 }, { 256, 32 }, { 256, 64 }, { 64, 128 }, { 256, 80 } };
    for (int i = 0; i < sizeof K / sizeof *K; i++) {
        kachelweg("CPU, 1 Kern", 0, 0, (uint16_t *)z, (uint16_t *)q, w, h, K[i][0], K[i][1], 0, 1);
        kachelweg("DMA holt", 1, 0, (uint16_t *)z, (uint16_t *)q, w, h, K[i][0], K[i][1], 0, 1);
    }
}

// ---- fünfter Teil: Holen und Bringen als zwei Ketten, die nie abreissen:
// `ne` Eingangs- und `na` Ausgangspuffer, Aufträge liegen im Voraus bereit
static void kette(int kb, int kh, int ne, int na, uint16_t *z, const uint16_t *q, int w, int h, bool drehen)
{
    const int kn = kb * kh * 2, qb = h, qh = w, nx = qb / kb, ny = qh / kh, n = nx * ny;
    uint16_t *e[4] = {}, *a[4] = {};
    for (int i = 0; i < ne; i++) if (!(e[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA))) goto weg;
    for (int i = 0; i < na; i++) if (!(a[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA))) goto weg;
    int64_t t = esp_timer_get_time();
    int geholt = 0;
    int64_t wh = 0, wb = 0;
    for (int i = 0; i < n; i++) {
        for (; geholt < n && geholt < i + ne; geholt++)
            esp32os_kachel_senden(geholt % ne, q, qb, qh, (geholt % nx) * kb, (geholt / nx) * kh, e[geholt % ne], kb, kh, 0, 0, kb, kh, false);
        const int k = i % ne, l = i % na, x = (i % nx) * kb, y = (i / nx) * kh;
        int64_t t0 = esp_timer_get_time();
        esp32os_kachel_warten(k);
        int64_t t1 = esp_timer_get_time();
        esp32os_kachel_warten(4 + l);
        wh += t1 - t0; wb += esp_timer_get_time() - t1;
        if (drehen) {
            esp_cache_msync(e[k], kn, ESP_CACHE_MSYNC_FLAG_DIR_M2C);
            esp32os_kachel_drehen(e[k], kb, a[l], kb, kh, false);
        }
        esp32os_kachel_senden(4 + l, a[l], kh, kb, 0, 0, z, w, h, y, h - x - kb, kh, kb, drehen);
    }
    for (int l = 0; l < na; l++) esp32os_kachel_warten(4 + l);
    t = esp_timer_get_time() - t;
    ESP_LOGW(TAG, "  Kette %3dx%3d, %d ein, %d aus%s: %6.2f ms je Bild; gewartet auf Holen %.2f, Bringen %.2f", kb, kh, ne, na, drehen ? "" : " (nur DMA)", t / 1000.0 * w * h / ((double)n * kb * kh), wh / 1000.0, wb / 1000.0);
weg:
    if (!e[ne - 1] || !a[na - 1]) ESP_LOGE(TAG, "  Kette %3dx%3d, %d ein, %d aus: kein interner RAM", kb, kh, ne, na);
    for (int i = 0; i < 4; i++) { free(e[i]); free(a[i]); }
}

static void fuenfter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    const short K[][4] = { { 128, 64, 2, 2 }, { 128, 64, 3, 2 }, { 128, 64, 4, 2 }, { 128, 128, 2, 1 }, { 128, 128, 2, 2 }, { 128, 128, 3, 2 }, { 256, 64, 2, 2 }, { 256, 64, 3, 1 }, { 64, 128, 3, 2 }, { 64, 128, 4, 3 } };
    for (int d = 1; d >= 0; d--)
        for (int i = 0; i < sizeof K / sizeof *K; i++) kette(K[i][0], K[i][1], K[i][2], K[i][3], (uint16_t *)z, (uint16_t *)q, w, h, d);
}

// ---- sechster Teil: der eigene Weg zur DMA (strang.c) gegen den Treiber
#include <stdatomic.h>
#include "esp_cpu.h"
int esp32os_strang_start(void);
bool esp32os_strang_beginnen(void);
void esp32os_strang_beenden(void);
volatile uint32_t *esp32os_strang_senden(int art, const uint16_t *q, int qb, int qh, int qx, int qy, uint16_t *z, int zb, int zh, int zx, int zy, int b, int h);
bool esp32os_strang_warten(volatile uint32_t *marke, bool wach);
void esp32os_cache_intern(void *p, size_t n, bool raus);
void esp32os_strang_zustand(char *t, size_t n);
extern int esp32os_strang_ende;
void esp32os_strang_sonde(const uint16_t *q, int qb, int qh, uint16_t *z, int ende, char *text, size_t n);

typedef struct {
    uint16_t *e[6], *a[4], *z;
    const uint16_t *q;
    volatile uint32_t *me[6], *ma[4];
    atomic_int naechstes, bereit[6], fort[4], fehler;
    int kb, kh, ne, na, n, nx, qb, qh;
    SemaphoreHandle_t s;
} strangband_t;
// Quelle um so viele Punkte versetzt (Fenster an krummer Stelle); beide Stränge reihum
static int VERSATZ, REIHUM;
// Gedreht wird am Cache vorbei: Danach ist nichts zurückzuschreiben
static int VORBEI;

static void strang_holen(strangband_t *b, int i)
{
    const int k = i % b->ne;
    if (i < b->n) {
        esp32os_cache_intern(b->e[k], b->kb * b->kh * 2, false);
        b->me[k] = esp32os_strang_senden(REIHUM ? i & 1 : 0, b->q, b->qb, b->qh, (i % b->nx) * b->kb, (i / b->nx) * b->kh, b->e[k], b->kb, b->kh, 0, 0, b->kb, b->kh);
    }
    atomic_store(&b->bereit[k], i + 1);
}

static void strang_arbeiten(strangband_t *b)
{
    for (;;) {
        const int i = atomic_fetch_add(&b->naechstes, 1);
        if (i >= b->n) return;
        const int k = i % b->ne, l = i % b->na, x = (i % b->nx) * b->kb, y = (i / b->nx) * b->kh;
        while (atomic_load(&b->bereit[k]) != i + 1) {}
        if (!esp32os_strang_warten(b->me[k], true)) { atomic_fetch_add(&b->fehler, 1); return; }
        while (i >= b->na && atomic_load(&b->fort[l]) != i - b->na + 1 && !atomic_load(&b->fehler)) {}
        if (!esp32os_strang_warten(b->ma[l], true)) { atomic_fetch_add(&b->fehler, 1); return; }
        esp32os_kachel_drehen(b->e[k], b->kb, VORBEI ? (uint16_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(b->a[l]) : b->a[l], b->kb, b->kh, false);
        if (!VORBEI) esp32os_cache_intern(b->a[l], b->kb * b->kh * 2, true);
        b->ma[l] = esp32os_strang_senden(REIHUM ? i & 1 : 1, b->a[l], b->kh, b->kb, 0, 0, b->z, b->qh, b->qb, y, b->qb - x - b->kb, b->kh, b->kb);
        atomic_store(&b->fort[l], i + 1);
        strang_holen(b, i + b->ne);
    }
}
static void strang_helfer(void *p) { strangband_t *b = p; strang_arbeiten(b); xSemaphoreGive(b->s); vTaskDelete(NULL); }

static void strangkette(int kb, int kh, int ne, int na, int kerne, uint16_t *z, const uint16_t *q, int w, int h)
{
    static strangband_t b;
    memset(&b, 0, sizeof b);
    const int kn = kb * kh * 2;
    bool da = true;
    for (int i = 0; i < ne; i++) da &= (b.e[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA)) != NULL;
    for (int i = 0; i < na; i++) da &= (b.a[i] = heap_caps_aligned_alloc(128, kn, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA)) != NULL;
    if (da) {
        b.kb = kb; b.kh = kh; b.ne = ne; b.na = na; b.z = z; b.q = q += VERSATZ; b.qb = h; b.qh = w; b.nx = h / kb; b.n = b.nx * (w / kh);
        b.s = xSemaphoreCreateBinary();
        memset(z, 0, (size_t)w * h * 2);
        esp_cache_msync(z, (size_t)w * h * 2, C2M);
        int64_t t = esp_timer_get_time();
        const bool ok = esp32os_strang_beginnen();
        for (int i = 0; i < ne; i++) strang_holen(&b, i);
        if (kerne > 1) xTaskCreatePinnedToCore(strang_helfer, "mess", 4096, &b, 20, NULL, !xPortGetCoreID());
        strang_arbeiten(&b);
        if (kerne > 1) xSemaphoreTake(b.s, portMAX_DELAY);
        for (int l = 0; l < na; l++) if (!esp32os_strang_warten(b.ma[l], true)) b.fehler++;
        char text[300] = "";
        if (b.fehler) esp32os_strang_zustand(text, sizeof text);
        esp32os_strang_beenden();
        t = esp_timer_get_time() - t;
        // stimmt das Bild?
        esp_cache_msync(z, (size_t)w * h * 2, ESP_CACHE_MSYNC_FLAG_DIR_M2C);
        int falsch = 0;
        for (int y = 0; y < (w / kh) * kh; y++) for (int x = 0; x < b.nx * kb; x++) falsch += z[(size_t)(h - 1 - x) * w + y] != q[(size_t)y * h + x];
        ESP_LOGW(TAG, "  Strang %3dx%3d, %d ein, %d aus, %d Kern(e), EOF %d, versetzt %d, reihum %d, vorbei %d: %6.2f ms je Bild; %d Fehler, %d Punkte falsch%s %s", kb, kh, ne, na, kerne, esp32os_strang_ende, VERSATZ, REIHUM, VORBEI, t / 1000.0 * w * h / ((double)b.n * kb * kh), (int)b.fehler, falsch, ok ? "" : ", keine Kanäle", text);
        vSemaphoreDelete(b.s);
    } else ESP_LOGE(TAG, "  Strang %3dx%3d: kein interner RAM", kb, kh);
    for (int i = 0; i < 6; i++) free(b.e[i]);
    for (int i = 0; i < 4; i++) free(b.a[i]);
}

// ---- achter Teil: Was kostet die Pflege des Caches je Kachel?
static void achter_kern(void *p)
{
    uint16_t *e = heap_caps_aligned_alloc(128, 16384, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA), *a = heap_caps_aligned_alloc(128, 16384, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    uint16_t *an = (uint16_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(a);
    uint32_t t[6] = { 0 };
    const int R = 200;
    for (int r = 0; e && a && r < R; r++) {
        uint32_t c = esp_cpu_get_cycle_count();
        esp32os_cache_intern(e, 16384, false); t[0] += esp_cpu_get_cycle_count() - c;
        memset(e, r, 16384);
        c = esp_cpu_get_cycle_count(); esp32os_kachel_drehen(e, 64, a, 64, 128, false); t[1] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); esp32os_cache_intern(a, 16384, true); t[2] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); for (int i = 0; i < 4096; i++) ((volatile uint32_t *)an)[i] = ((uint32_t *)e)[i]; t[3] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); esp32os_cache_intern(e, 16384, true); t[4] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); esp32os_cache_intern(e, 4096, false); t[5] += esp_cpu_get_cycle_count() - c;
    }
    const float us = R * 360.0f;
    ESP_LOGW(TAG, "Kern %d, 16 KB in us: weg %.1f, drehen %.1f + raus %.1f, Wort für Wort am Cache vorbei %.1f, raus (voll) %.1f, weg 4 KB %.1f", (int)xPortGetCoreID(), t[0] / us, t[1] / us, t[2] / us, t[3] / us, t[4] / us, t[5] / us);
    free(e); free(a);
    if (p) { xSemaphoreGive((SemaphoreHandle_t)p); vTaskDelete(NULL); }
}
static void achter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    if (esp32os_strang_start()) return;
    ESP_LOGW(TAG, "ein Kern:");
    achter_kern(NULL);
    ESP_LOGW(TAG, "beide Kerne zugleich:");
    SemaphoreHandle_t s = xSemaphoreCreateBinary();
    xTaskCreatePinnedToCore(achter_kern, "acht", 4096, s, 20, NULL, !xPortGetCoreID());
    achter_kern(NULL);
    xSemaphoreTake(s, portMAX_DELAY);
    vSemaphoreDelete(s);
}

// ---- neunter Teil: Wie viel lässt der Cache der 2D-DMA übrig, wenn Programme zeichnen?
typedef struct { uint16_t *bild; int w, h, art; volatile bool halt, laeuft; volatile uint32_t zeilen; } last_t;
static void lastfaden(void *p)
{
    last_t *a = p;
    const int kern = xPortGetCoreID();
    uint32_t v = 0, n = 0;
    uint16_t *b = a->bild + (kern ? a->w * (a->h / 2) : 0);
    const int h = a->h / 2;
    while (!a->halt) {
        // je Zeile des Bilds eine neue Zeile im Cache, wie am Rand eines Fensters
        const int x = (n / h) * 64 % (a->w - 64);
        const int y = n % h;
        uint16_t *z = b + (size_t)y * a->w + x;
        if (a->art == 1) for (int i = 0; i < 20; i++) z[i] = (uint16_t)n;
        else if (a->art == 2) for (int i = 0; i < 20; i++) v += z[i];
        else memcpy(z, b + (size_t)(h - 1 - y) * a->w + x, 128);
        n++;
        a->zeilen = n;
    }
    __asm__ volatile("" : : "r"(v));
    a->laeuft = false;
    vTaskDelete(NULL);
}
static void regler(axi_icm_ll_master_id_t m, int stufe)
{
    for (int k = 0; k < 2; k++) {
        if (stufe >= 0) { axi_icm_ll_set_qos_peak_transaction_rate(m, stufe - 1, stufe, k); axi_icm_ll_set_qos_burstiness(m, 8, k); continue; }
        while (AXI_ICM_QOS.cmd.reg_axi_cmd_en) {}
        AXI_ICM_QOS.data.val = 0;
        AXI_ICM_QOS.cmd.reg_axi_rd_wr_cmd = 1; AXI_ICM_QOS.cmd.reg_rd_wr_chan = k; AXI_ICM_QOS.cmd.reg_axi_master_port = m; AXI_ICM_QOS.cmd.reg_axi_cmd = 0; AXI_ICM_QOS.cmd.reg_axi_cmd_en = 1;
        while (AXI_ICM_QOS.cmd.reg_axi_cmd_en) {}
    }
}
static void neunter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    static const char *LAST[] = { "ohne", "Spalten schreiben", "Spalten lesen", "kopieren" };
    static const struct { const char *name; int dma, dsi, stufe; } WIE[] = {
        { "alle gleich", 0, 0, -1 }, { "DMA vor, 1/32", 1, 2, 4 }, { "DMA vor, 1/64", 1, 2, 5 }, { "DMA vor, 1/128", 1, 2, 6 }, { "DMA vor, 1/256", 1, 2, 7 },
    };
    const int kb = w > 500 ? 64 : 80, kh = w > 500 ? 128 : 100;
    uint16_t *a = heap_caps_aligned_alloc(128, kb * kh * 2, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    if (!a || esp32os_strang_start() || !esp32os_strang_beginnen()) return;
    const UBaseType_t prio = uxTaskPriorityGet(NULL);
    vTaskPrioritySet(NULL, 20); // vor den Programmen, die auch auf diesem Kern laufen
    for (int f = 0; f < 5; f++) {
        axi_icm_ll_set_dma2d_qos_arbiter_prio(WIE[f].dma, WIE[f].dma);
        axi_icm_ll_set_dw_gdma_qos_arbiter_prio(0, WIE[f].dsi, WIE[f].dsi); axi_icm_ll_set_dw_gdma_qos_arbiter_prio(1, WIE[f].dsi, WIE[f].dsi);
        regler(AXI_ICM_MASTER_DMA2D, WIE[f].stufe);
        for (int l = 0; l < 4; l++) for (int kerne = l ? 1 : 2; kerne <= 2; kerne++) for (int holen = 0; holen < 2; holen++) {
            last_t t[2] = { { (uint16_t *)q, w, h * 2, l, false, false, 0 }, { (uint16_t *)q, w, h * 2, l, false, false, 0 } };
            for (int k = 0; l && k < kerne; k++) { t[k].laeuft = true; xTaskCreatePinnedToCore(lastfaden, "last", 4096, &t[k], 5, NULL, k ? xPortGetCoreID() : !xPortGetCoreID()); }
            vTaskDelay(5);
            volatile uint32_t *m[24] = { 0 };
            uint32_t geschickt = 0, fertig = 0, still = 0, laengste = 0;
            MIPI_DSI_BRIDGE.int_clr.val = ~0u;
            const uint32_t z0 = t[0].zeilen + t[1].zeilen;
            const int64_t t0 = esp_timer_get_time();
            while (esp_timer_get_time() - t0 < 60000) {
                const uint32_t vorher = fertig;
                while (fertig < geschickt && !(*m[fertig % 24] >> 31)) fertig++;
                if (fertig == vorher && geschickt) { if (++still > laengste) laengste = still; } else still = 0;
                while (geschickt - fertig < 24) {
                    const int i = geschickt % ((w / kb) * (h / kh)), x = i % (w / kb) * kb, y = i / (w / kb) * kh;
                    m[geschickt++ % 24] = holen ? esp32os_strang_senden(0, (uint16_t *)z, w, h, x, y, a, kb, kh, 0, 0, kb, kh) : esp32os_strang_senden(1, a, kb, kh, 0, 0, (uint16_t *)z, w, h, x, y, kb, kh);
                }
                vTaskDelay(1);
            }
            const double ms = (esp_timer_get_time() - t0) / 1000.0;
            const uint32_t zz = t[0].zeilen + t[1].zeilen - z0, unter = MIPI_DSI_BRIDGE.int_raw.val;
            for (int k = 0; k < 24; k++) esp32os_strang_warten(m[k], true);
            for (int k = 0; k < 2; k++) t[k].halt = true;
            while (t[0].laeuft || t[1].laeuft) vTaskDelay(1);
            ESP_LOGW(TAG, "%s, %s auf %d Kern(en), %s: DMA %.0f MB/s, stillgestanden bis %u ms, Programme %.0f Zeilen/ms, Brücke %08x", WIE[f].name, LAST[l], l ? kerne : 0, holen ? "holen" : "bringen", fertig * (kb * kh * 2) / ms / 1000, (unsigned)laengste, zz / ms, (unsigned)unter);
        }
    }
    axi_icm_ll_set_dma2d_qos_arbiter_prio(0, 0);
    axi_icm_ll_set_dw_gdma_qos_arbiter_prio(0, 0, 0); axi_icm_ll_set_dw_gdma_qos_arbiter_prio(1, 0, 0);
    regler(AXI_ICM_MASTER_DMA2D, -1);
    vTaskPrioritySet(NULL, prio);
    esp32os_strang_beenden();
    free(a);
}

// ---- siebter Teil: Was kostet ein Fenster an krummer Stelle?
static void siebter_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    if (esp32os_strang_start()) { ESP_LOGE(TAG, "kein Strang"); return; }
    const short K[][4] = { { 64, 128, 4, 2 }, { 128, 64, 4, 2 }, { 128, 128, 3, 2 }, { 256, 32, 4, 2 }, { 256, 64, 3, 2 } };
    const short V[] = { 0, 2, 8, 32, 38 };
    for (REIHUM = 0; REIHUM < 2; REIHUM++)
        for (int i = 0; i < sizeof K / sizeof *K; i++)
            for (int v = 0; v < sizeof V / sizeof *V; v++) {
                VERSATZ = V[v];
                strangkette(K[i][0], K[i][1], K[i][2], K[i][3], 2, (uint16_t *)z, (uint16_t *)q, w, h);
            }
    VERSATZ = REIHUM = 0;
}

static void sechster_teil(uint8_t *q, uint8_t *z, int w, int h)
{
    if (esp32os_strang_start()) { ESP_LOGE(TAG, "kein Strang"); return; }
    uint16_t *drei = heap_caps_aligned_alloc(128, 3 * 16384, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    for (int i = 0; drei && i < 10; i++) {
        static char text[500];
        esp32os_strang_sonde((uint16_t *)q, h, w, drei, i, text, sizeof text);
        for (int k = 0; k < strlen(text); k += 150) ESP_LOGW(TAG, "Sonde %.150s", text + k);
    }
    free(drei);
    uint16_t *e = heap_caps_aligned_alloc(128, 16384, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA), *a = heap_caps_aligned_alloc(128, 16384, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
    if (!e || !a) return;
    uint32_t t[7] = { 0 };
    for (int r = 0; r < 20; r++) {
        uint32_t c = esp_cpu_get_cycle_count();
        esp32os_kachel_senden(0, (uint16_t *)q, h, w, 0, 0, e, 64, 128, 0, 0, 64, 128, false);
        t[0] += esp_cpu_get_cycle_count() - c;
        esp32os_kachel_warten(0);
        memset(a, r, 16384);
        c = esp_cpu_get_cycle_count(); esp_cache_msync(a, 16384, C2M); t[1] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); esp_cache_msync(a, 16384, ESP_CACHE_MSYNC_FLAG_DIR_M2C); t[2] += esp_cpu_get_cycle_count() - c;
        memset(a, r, 16384);
        c = esp_cpu_get_cycle_count(); esp32os_cache_intern(a, 16384, true); t[3] += esp_cpu_get_cycle_count() - c;
        c = esp_cpu_get_cycle_count(); esp32os_cache_intern(a, 16384, false); t[4] += esp_cpu_get_cycle_count() - c;
        if (!esp32os_strang_beginnen()) break;
        c = esp_cpu_get_cycle_count();
        volatile uint32_t *m = esp32os_strang_senden(0, (uint16_t *)q, h, w, 0, 0, e, 64, 128, 0, 0, 64, 128);
        t[5] += esp_cpu_get_cycle_count() - c;
        esp32os_strang_warten(m, true);
        c = esp_cpu_get_cycle_count(); esp32os_strang_beenden(); t[6] += esp_cpu_get_cycle_count() - c;
    }
    const float us = 20 * 360.0f;
    ESP_LOGW(TAG, "Kosten je Aufruf in us: Treiber senden %.1f, msync 16 KB raus %.1f weg %.1f, intern raus %.1f weg %.1f, Strang senden %.1f, beenden %.1f", t[0] / us, t[1] / us, t[2] / us, t[3] / us, t[4] / us, t[5] / us, t[6] / us);
    free(e); free(a);
    const short K[][4] = { { 64, 128, 4, 2 }, { 64, 128, 6, 3 }, { 128, 64, 4, 2 }, { 128, 128, 3, 2 }, { 128, 128, 4, 2 } };
    for (esp32os_strang_ende = 1; esp32os_strang_ende >= 0; esp32os_strang_ende--)
        for (int i = 0; i < sizeof K / sizeof *K; i++)
            for (int kerne = 1; kerne <= 2; kerne++) strangkette(K[i][0], K[i][1], K[i][2], K[i][3], kerne, (uint16_t *)z, (uint16_t *)q, w, h);
    esp32os_strang_ende = 1;
}

#include "esp32p4/rom/cache.h"
static void cache_teil(uint8_t *z, int n)
{
    for (int i = 0; i < 4; i++) {
        if (i < 2) memset(z, i, n);
        portMUX_TYPE m = portMUX_INITIALIZER_UNLOCKED;
        portENTER_CRITICAL(&m);
        int64_t t = esp_timer_get_time();
        Cache_WriteBack_All(CACHE_MAP_L1_DCACHE);
        int64_t u = esp_timer_get_time();
        Cache_WriteBack_All(CACHE_MAP_L2_CACHE);
        int64_t v = esp_timer_get_time();
        portEXIT_CRITICAL(&m);
        int64_t x = esp_timer_get_time();
        esp_cache_msync(z, n, ESP_CACHE_MSYNC_FLAG_DIR_C2M);
        ESP_LOGW(TAG, "  Cache ganz zurückschreiben (%s): L1 %lld us, L2 %lld us; Bereich %d KB: %lld us", i < 2 ? "voll" : "sauber", u - t, v - u, n / 1024, esp_timer_get_time() - x);
    }
}

void esp32os_panelmess(int w, int h)
{
    const size_t n = (size_t)w * h * 2, n4 = n * 2;
    BILD = w * h;
    uint8_t *q = heap_caps_aligned_alloc(128, n4, MALLOC_CAP_SPIRAM), *z = heap_caps_aligned_alloc(128, n, MALLOC_CAP_SPIRAM), *v = heap_caps_aligned_alloc(128, n4, MALLOC_CAP_SPIRAM);
    if (!q || !z || !v) { ESP_LOGE(TAG, "kein Speicher"); return; }
    for (size_t i = 0; i < n4 / 4; i++) { ((uint32_t *)q)[i] = i * 2654435761u; ((uint32_t *)v)[i] = i * 40503u; }
    esp_cache_msync(q, n4, C2M); esp_cache_msync(v, n4, C2M);
    if (esp32os_kacheln_start()) { ESP_LOGE(TAG, "keine 2D-DMA"); return; }
    neunter_teil(q, z, w, h);
    achter_teil(q, z, w, h);
    siebter_teil(q, z, w, h);
    sechster_teil(q, z, w, h);
    cache_teil(z, w * h * 2);
    fuenfter_teil(q, z, w, h);
    dritter_teil(q, z, w, h);
    vierter_teil(q, z, w, h);
    for (int k = 1; k <= 2; k++) {
        cpu_fall("lesen (PIE)", 2, z, q, w, h, k);
        cpu_fall("memset", 3, z, q, w, h, k);
        cpu_fall("memcpy", 0, z, q, w, h, k);
        cpu_fall("kopieren (PIE)", 1, z, q, w, h, k);
        cpu_fall("drehen 8x8 (PIE)", 4, z, q, w, h, k);
    }
    zweiter_teil(q, z, w, h);
    // AHB-DMA
    async_memcpy_config_t mc = ASYNC_MEMCPY_DEFAULT_CONFIG();
    mc.backlog = 4; mc.dma_burst_size = 64;
    async_memcpy_handle_t mh = NULL;
    SemaphoreHandle_t s = xSemaphoreCreateBinary();
    if (esp_async_memcpy_install(&mc, &mh) == ESP_OK) {
        for (int r = 0; r < 3; r++) {
            int64_t t = esp_timer_get_time();
            esp_err_t e = esp_async_memcpy(mh, z, q, n, dma_fertig, s);
            if (e == ESP_OK) xSemaphoreTake(s, portMAX_DELAY);
            t = esp_timer_get_time() - t;
            if (r) ESP_LOGW(TAG, "DMA-Kopie: %.2f ms je Bild, %.0f MB/s (%s)", t / 1000.0, n / (double)t, esp_err_to_name(e));
        }
        esp_async_memcpy_uninstall(mh);
    }
    // PPA
    ppa_client_handle_t srm = NULL, bl = NULL, fu = NULL;
    ppa_client_config_t c = { .oper_type = PPA_OPERATION_SRM, .max_pending_trans_num = 1, .data_burst_length = PPA_DATA_BURST_LENGTH_128 };
    ppa_register_client(&c, &srm); c.oper_type = PPA_OPERATION_BLEND; ppa_register_client(&c, &bl); c.oper_type = PPA_OPERATION_FILL; ppa_register_client(&c, &fu);
    for (int r = 0; r < 2; r++) {
        for (int drehen = 0; drehen < 2; drehen++) {
            for (int teile = 1; teile <= 8; teile *= 8) {
                int64_t t = esp_timer_get_time(); esp_err_t e = ESP_OK;
                const int qw = drehen ? h : w, qh = (drehen ? w : h) / teile;
                for (int i = 0; i < teile; i++) {
                    ppa_srm_oper_config_t o = {
                        .in = { .buffer = q, .pic_w = qw, .pic_h = drehen ? w : h, .block_w = qw, .block_h = qh, .block_offset_y = i * qh, .srm_cm = PPA_SRM_COLOR_MODE_RGB565 },
                        .out = { .buffer = z, .buffer_size = n, .pic_w = w, .pic_h = h, .block_offset_x = drehen ? i * qh : 0, .block_offset_y = drehen ? 0 : i * qh, .srm_cm = PPA_SRM_COLOR_MODE_RGB565 },
                        .rotation_angle = drehen ? PPA_SRM_ROTATION_ANGLE_90 : PPA_SRM_ROTATION_ANGLE_0, .scale_x = 1, .scale_y = 1, .mode = PPA_TRANS_MODE_BLOCKING };
                    e |= ppa_do_scale_rotate_mirror(srm, &o);
                }
                t = esp_timer_get_time() - t;
                if (r) ESP_LOGW(TAG, "PPA SRM %s in %d Teilen: %.2f ms je Bild (%s)", drehen ? "90 Grad" : "0 Grad", teile, t / 1000.0, esp_err_to_name(e));
            }
        }
        const struct { const char *name; ppa_blend_color_mode_t vg, hg, aus; } F[] = {
            { "ARGB8888 auf RGB565", PPA_BLEND_COLOR_MODE_ARGB8888, PPA_BLEND_COLOR_MODE_RGB565, PPA_BLEND_COLOR_MODE_RGB565 },
            { "RGB565 fest auf RGB565", PPA_BLEND_COLOR_MODE_RGB565, PPA_BLEND_COLOR_MODE_RGB565, PPA_BLEND_COLOR_MODE_RGB565 },
            { "A8 auf RGB565", PPA_BLEND_COLOR_MODE_A8, PPA_BLEND_COLOR_MODE_RGB565, PPA_BLEND_COLOR_MODE_RGB565 },
        };
        for (int f = 0; f < 3; f++) {
            ppa_blend_oper_config_t o = {
                .in_bg = { .buffer = q, .pic_w = w, .pic_h = h, .block_w = w, .block_h = h, .blend_cm = F[f].hg },
                .in_fg = { .buffer = v, .pic_w = w, .pic_h = h, .block_w = w, .block_h = h, .blend_cm = F[f].vg },
                .out = { .buffer = z, .buffer_size = n, .pic_w = w, .pic_h = h, .blend_cm = F[f].aus },
                .bg_alpha_update_mode = PPA_ALPHA_NO_CHANGE, .fg_alpha_update_mode = f == 1 ? PPA_ALPHA_FIX_VALUE : PPA_ALPHA_NO_CHANGE, .fg_alpha_fix_val = 128, .mode = PPA_TRANS_MODE_BLOCKING };
            int64_t t = esp_timer_get_time(); esp_err_t e = ppa_do_blend(bl, &o); t = esp_timer_get_time() - t;
            if (r) ESP_LOGW(TAG, "PPA mischen %s: %.2f ms je Bild (%s)", F[f].name, t / 1000.0, esp_err_to_name(e));
        }
        ppa_fill_oper_config_t o = { .out = { .buffer = z, .buffer_size = n, .pic_w = w, .pic_h = h, .fill_cm = PPA_FILL_COLOR_MODE_RGB565 }, .fill_block_w = w, .fill_block_h = h, .fill_argb_color = { .val = 0xff336699 }, .mode = PPA_TRANS_MODE_BLOCKING };
        int64_t t = esp_timer_get_time(); esp_err_t e = ppa_do_fill(fu, &o); t = esp_timer_get_time() - t;
        if (r) ESP_LOGW(TAG, "PPA füllen: %.2f ms je Bild (%s)", t / 1000.0, esp_err_to_name(e));
    }
    ppa_unregister_client(srm); ppa_unregister_client(bl); ppa_unregister_client(fu);
    free(q); free(z); free(v);
}
