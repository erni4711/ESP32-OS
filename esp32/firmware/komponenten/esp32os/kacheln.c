// H5: Kacheln vom internen RAM in den Bildspeicher (PSRAM), ohne CPU.
//
// Die 2D-DMA kopiert ein Rechteck in ein Rechteck eines grösseren Bilds. Der
// fertige Baustein von ESP-IDF (esp_async_fbcpy) teilt seine Einstellungen
// zwischen allen Aufrufern; zwei Kerne kämen sich dort in die Quere. Darum
// hier je Platz ein eigener Auftrag mit eigenen Deskriptoren.
#include <string.h>
#include "esp_cache.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_private/dma2d.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "hal/dma2d_types.h"
#include "soc/dma2d_channel.h"

// (so viele wie in kacheln.rs)
#define PLAETZE 18
#define C2M ESP_CACHE_MSYNC_FLAG_DIR_C2M

typedef struct {
    dma2d_descriptor_align8_t *tx, *rx;
    dma2d_trans_config_t conf;
    dma2d_trans_t *trans;
    volatile bool laeuft;
    volatile TaskHandle_t wartet;
    SemaphoreHandle_t da; // statt `wartet`: für einen Faden, der keiner von uns ist
} platz_t;

static platz_t P[PLAETZE];
static platz_t block; // `esp32os_block_kopieren`
static SemaphoreHandle_t block_dran;
static volatile bool block_kaputt;
static dma2d_pool_handle_t pool;
#define DESK 128 // Deskriptor in eigenen Cache-Zeilen

static bool IRAM_ATTR fertig(dma2d_channel_handle_t k, dma2d_event_data_t *e, void *u)
{
    platz_t *p = u;
    p->laeuft = false;
    BaseType_t w = pdFALSE;
    TaskHandle_t t = p->wartet;
    if (p->da) xSemaphoreGiveFromISR(p->da, &w);
    else if (t) vTaskNotifyGiveFromISR(t, &w);
    return w == pdTRUE;
}

static bool IRAM_ATTR dran(uint32_t n, const dma2d_trans_channel_info_t *k, void *u)
{
    platz_t *p = u;
    dma2d_channel_handle_t tx = NULL, rx = NULL;
    for (uint32_t i = 0; i < n; i++) {
        if (k[i].dir == DMA2D_CHANNEL_DIRECTION_TX) tx = k[i].chan;
        else rx = k[i].chan;
    }
    dma2d_trigger_t a = { .periph = DMA2D_TRIG_PERIPH_M2M, .periph_sel_id = SOC_DMA2D_TRIG_PERIPH_M2M_TX };
    dma2d_connect(tx, &a);
    a.periph_sel_id = SOC_DMA2D_TRIG_PERIPH_M2M_RX;
    dma2d_connect(rx, &a);
    dma2d_rx_event_callbacks_t cb = { .on_recv_eof = fertig };
    dma2d_register_rx_event_callbacks(rx, &cb, p);
    dma2d_set_desc_addr(tx, (intptr_t)p->tx);
    dma2d_set_desc_addr(rx, (intptr_t)p->rx);
    dma2d_start(tx);
    dma2d_start(rx);
    return false;
}

static bool einrichten(platz_t *p)
{
    p->tx = heap_caps_aligned_calloc(DESK, 1, DESK, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
    p->rx = heap_caps_aligned_calloc(DESK, 1, DESK, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
    p->trans = heap_caps_calloc(1, dma2d_get_trans_elm_size(), MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT);
    p->conf = (dma2d_trans_config_t){ .tx_channel_num = 1, .rx_channel_num = 1, .channel_flags = DMA2D_CHANNEL_FUNCTION_FLAG_SIBLING, .on_job_picked = dran, .user_config = p };
    return p->tx && p->rx && p->trans;
}

int esp32os_kacheln_start(void)
{
    if (pool) return 0;
    for (int i = 0; i < PLAETZE; i++) if (!einrichten(&P[i])) return ESP_ERR_NO_MEM;
    // (fehlt der Platz dafür, kopiert die CPU)
    block.da = xSemaphoreCreateBinary();
    block_dran = xSemaphoreCreateMutex();
    if (!einrichten(&block) || !block.da) block_kaputt = true;
    dma2d_pool_config_t c = {};
    return dma2d_acquire_pool(&c, &pool);
}

// Wartet, bis der Auftrag auf Platz `i` fertig ist; false nach 200 ms.
bool esp32os_kachel_warten(int i)
{
    platz_t *p = &P[i];
    TickType_t bis = xTaskGetTickCount() + pdMS_TO_TICKS(200);
    // meist fehlen nur Mikrosekunden: kurz nachsehen, bevor die Aufgabe ruht
    for (int k = 0; k < 400 && p->laeuft; k++) asm volatile("nop");
    while (p->laeuft) {
        p->wartet = xTaskGetCurrentTaskHandle();
        if (p->laeuft) ulTaskNotifyTake(pdTRUE, 1);
        p->wartet = NULL;
        if (p->laeuft && (int32_t)(xTaskGetTickCount() - bis) > 0) return false;
    }
    return true;
}

// Was die CPU geschrieben hat, steht danach im Speicher (die DMA liest dort).
void esp32os_cache_raus(const void *p, size_t n)
{
    esp_cache_msync((void *)p, n, C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED);
}

// Der Cache vergisst ganze Zeilen: Gleich schreibt die DMA dorthin.
void esp32os_cache_weg(void *p, size_t n)
{
    esp_cache_msync(p, n, ESP_CACHE_MSYNC_FLAG_DIR_M2C);
}

static void deskriptor(dma2d_descriptor_align8_t *d, const void *bild, int bb, int bh, int x, int y, int b, int h)
{
    memset(d, 0, sizeof(*d));
    d->buffer = (void *)bild;
    d->dma2d_en = 1;
    d->suc_eof = 1;
    d->ha_length = bb;
    d->va_size = bh;
    d->hb_length = b;
    d->vb_size = h;
    d->x = x;
    d->y = y;
    d->pbyte = DMA2D_DESCRIPTOR_PBYTE_2B0_PER_PIXEL;
    d->mode = DMA2D_DESCRIPTOR_BLOCK_RW_MODE_SINGLE;
    d->owner = DMA2D_DESCRIPTOR_BUFFER_OWNER_DMA;
    esp_cache_msync(d, DESK, C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
}

// Rechteck b × h (RGB565) von (qx, qy) im Bild q (qb × qh) nach (zx, zy) im
// Bild z (zb × zh). `cache`: Quelle steht noch im Cache der CPU.
int esp32os_kachel_senden(int i, const uint16_t *q, int qb, int qh, int qx, int qy, uint16_t *z, int zb, int zh, int zx, int zy, int b, int h, bool cache)
{
    platz_t *p = &P[i];
    // Nach 200 ms wartet niemand mehr, der Auftrag steht aber noch beim
    // Treiber: Ein zweites Mal eingereiht, zerrisse er dessen Warteschlange
    if (p->laeuft) return ESP_ERR_INVALID_STATE;
    if (cache) esp_cache_msync((void *)q, (size_t)qb * qh * 2, C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED);
    deskriptor(p->tx, q, qb, qh, qx, qy, b, h);
    deskriptor(p->rx, z, zb, zh, zx, zy, b, h);
    p->laeuft = true;
    esp_err_t e = dma2d_enqueue(pool, &p->conf, p->trans);
    if (e != ESP_OK) p->laeuft = false;
    return e;
}

bool esp32os_strang_ruht(void);

// Ein grosses Rechteck b × h (RGB565) von einem Bild in ein anderes, beide im
// PSRAM: für die Programme (kern::kopierer), wenn gerade kein Bild entsteht.
// Kommt eines dazwischen, hört es nach dem Streifen auf: Das Bild bekommt so
// lange nur ein Kanalpaar. Liefert, wie viele Zeilen es wurden. Im Ziel gehört
// alles zwischen dem ersten und dem letzten Punkt dem Rufer, samt den
// Cache-Zeilen darum.
int esp32os_block_kopieren(const uint16_t *q, int qb, int qh, int qx, int qy, uint16_t *z, int zb, int zh, int zx, int zy, int b, int h)
{
    // (am Waveshare gut eine halbe ms)
    const int streifen = 32768 / b > 0 ? 32768 / b : 1;
    if (block_kaputt || !esp32os_strang_ruht() || xSemaphoreTake(block_dran, 0) != pdTRUE) return 0;
    const uintptr_t a = ((uintptr_t)(z + (size_t)zy * zb + zx)) & ~(uintptr_t)127;
    const uintptr_t e = ((uintptr_t)(z + (size_t)(zy + h - 1) * zb + zx + b) + 127) & ~(uintptr_t)127;
    esp_cache_msync((void *)(q + (size_t)qy * qb), (size_t)qb * h * 2, C2M | ESP_CACHE_MSYNC_FLAG_UNALIGNED);
    esp_cache_msync((void *)a, e - a, C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
    int fertige = 0;
    while (fertige < h && (fertige == 0 || esp32os_strang_ruht())) {
        const int n = h - fertige < streifen ? h - fertige : streifen;
        deskriptor(block.tx, q, qb, qh, qx, qy + fertige, b, n);
        deskriptor(block.rx, z, zb, zh, zx, zy + fertige, b, n);
        block.laeuft = true;
        if (dma2d_enqueue(pool, &block.conf, block.trans) != ESP_OK) {
            block.laeuft = false;
            break;
        }
        // (länger als ein Bild wartet es nie auf seinen Kanal)
        if (xSemaphoreTake(block.da, pdMS_TO_TICKS(2000)) != pdTRUE) {
            ESP_LOGE("kacheln", "Kopie hängt");
            block_kaputt = true;
            break;
        }
        fertige += n;
    }
    // (was jemand inzwischen davon las, ist alt)
    esp_cache_msync((void *)a, e - a, ESP_CACHE_MSYNC_FLAG_DIR_M2C);
    xSemaphoreGive(block_dran);
    return fertige;
}

// Block aus 8 × 8 Punkten um 90° gegen den Uhrzeigersinn (PIE; kennt nur die
// Register x8–x15 und x24–x31). Mit negativen Zeilenlängen: andersherum.
static inline __attribute__((always_inline)) void block8(uint8_t *z_, int bz_, const uint8_t *q_, int bq_)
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
        "esp.vst.128.xp q7, %[z], %[bz]\n esp.vst.128.xp q6, %[z], %[bz]\n"
        "esp.vst.128.xp q5, %[z], %[bz]\n esp.vst.128.xp q4, %[z], %[bz]\n"
        "esp.vst.128.xp q3, %[z], %[bz]\n esp.vst.128.xp q2, %[z], %[bz]\n"
        "esp.vst.128.xp q1, %[z], %[bz]\n esp.vst.128.xp q0, %[z], %[bz]\n"
        : [q] "+r"(q), [z] "+r"(z) : [bq] "r"(bq), [bz] "r"(bz) : "memory");
}

// Kachel b × h (Vielfache von 8) aus q (Zeile qb Punkte) nach z drehen; z
// wird h breit und b hoch. Gegen den Uhrzeigersinn: Punkt (x, y) → Zeile
// b−1−x, Spalte y; `um`: Zeile x, Spalte h−1−y. Alles 16-Byte-ausgerichtet.
void IRAM_ATTR esp32os_kachel_drehen(const uint16_t *q_, int qb, uint16_t *z_, int b, int h, bool um)
{
    const uint8_t *q = (const uint8_t *)q_;
    uint8_t *z = (uint8_t *)z_;
    const int bq = qb * 2, bz = h * 2;
    for (int y = 0; y < h; y += 8)
        for (int x = 0; x < b; x += 8) {
            const uint8_t *a = q + (size_t)y * bq + x * 2;
            if (um) block8(z + (size_t)(x + 7) * bz + (h - 8 - y) * 2, -bz, a + 7 * bq, -bq);
            else block8(z + (size_t)(b - 8 - x) * bz + y * 2, bz, a, bq);
        }
}
