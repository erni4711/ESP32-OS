// ESP32-OS: Hardware-JPEG-Dekoder des ESP32-P4 (esp_driver_jpeg) für den
// Bildbetrachter (P2). Legacy-Ausgabe YUV444, native Apps RGB565
// (Graustufen: 1 Byte). Bei YUV444 rechnet Rust nach RGB mit vollem
// JFIF-Bereich um – die Farbumrechnung der
// DMA2D-Einheit (BT.601/709) rechnet mit TV-Bereich und übersättigt.
// Nur Baseline-JPEG: der Treiber lehnt progressive Bilder ab (kein SOF0).

#include <stdbool.h>
#include <string.h>
#include "driver/jpeg_decode.h"
#include "esp_private/esp_cache_private.h"
#include "esp_heap_caps.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"

static jpeg_decoder_handle_t dekoder;
static SemaphoreHandle_t sperre;
static StaticSemaphore_t sperre_puffer;
static portMUX_TYPE sperre_mux = portMUX_INITIALIZER_UNLOCKED;

static int ausrichten(int v, int a) { return (v + a - 1) / a * a; }

// Aus dem Speicher der Programme (firmware/src/jpeg.rs). Er kommt zuerst dran:
// Beim Start des Guition blieben dem Heap des Systems sonst für 0,2 s nur
// noch 141 KB, während das WLAN startet (26.12.)
void *esp32os_jpeg_platz(size_t n);
void esp32os_jpeg_platz_frei(void *p, size_t n);

// Dekodiert `daten` und ruft für das Ergebnis `fertig(ziel, bytes, breite,
// hoehe, zeilenbreite, bytes_je_pixel)` auf (3 = YUV444, 2 = RGB565 LE, 1 = grau;
// Zeilen mit `zeilenbreite` Pixeln). Rückgabe: 0 ok, sonst ESP-Fehlercode
// (progressive JPEGs: kein SOF0 → ESP_ERR_NOT_FOUND/NOT_SUPPORTED).
static int dekodieren(const uint8_t *daten, uint32_t laenge, void *ziel,
                     void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t),
                     int rgb565) {
    taskENTER_CRITICAL(&sperre_mux);
    if (sperre == NULL) sperre = xSemaphoreCreateMutexStatic(&sperre_puffer);
    taskEXIT_CRITICAL(&sperre_mux);
    if (sperre == NULL) return ESP_ERR_NO_MEM;
    xSemaphoreTake(sperre, portMAX_DELAY);
    int r = ESP_OK;
    uint8_t *ein = NULL, *aus = NULL, *geliehen = NULL;
    size_t geliehen_n = 0;
    if (dekoder == NULL) {
        jpeg_decode_engine_cfg_t cfg = {.intr_priority = 0, .timeout_ms = 2000};
        r = jpeg_new_decoder_engine(&cfg, &dekoder);
        if (r != ESP_OK) goto ende;
    }
    jpeg_decode_picture_info_t info;
    r = jpeg_decoder_get_info(daten, laenge, &info);
    if (r != ESP_OK) goto ende;
    // Ausgabe auf ganze MCUs (16×16 bei 4:2:0, 16×8 bei 4:2:2, sonst 8×8)
    int mw = 8, mh = 8;
    if (info.sample_method == JPEG_DOWN_SAMPLING_YUV420) { mw = 16; mh = 16; }
    else if (info.sample_method == JPEG_DOWN_SAMPLING_YUV422) { mw = 16; }
    int zb = ausrichten(info.width, mw), zh = ausrichten(info.height, mh);
    int grau = info.sample_method == JPEG_DOWN_SAMPLING_GRAY;
    int bpp = grau ? 1 : rgb565 ? 2 : 3;
    jpeg_decode_memory_alloc_cfg_t ein_cfg = {.buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER};
    size_t ein_n = 0, aus_n = 0, linie = 0;
    ein = jpeg_alloc_decoder_mem(laenge, &ein_cfg, &ein_n);
    // wie jpeg_alloc_decoder_mem, aber ohne den Puffer (bis 2,8 MB) zu leeren:
    // Die Einheit beschreibt ihn ganz, gelesen wird er nur, wenn sie fertig ist
    r = esp_cache_get_alignment(MALLOC_CAP_SPIRAM, &linie);
    if (r != ESP_OK) goto ende;
    aus_n = ((size_t)zb * zh * bpp + linie - 1) / linie * linie;
    geliehen_n = aus_n + linie;
    geliehen = esp32os_jpeg_platz(geliehen_n);
    if (geliehen) aus = (uint8_t *)(((uintptr_t)geliehen + linie - 1) / linie * linie);
    else aus = heap_caps_aligned_alloc(linie, aus_n, MALLOC_CAP_SPIRAM);
    if (ein == NULL || aus == NULL) { r = ESP_ERR_NO_MEM; goto ende; }
    memcpy(ein, daten, laenge);
    jpeg_decode_cfg_t dcfg = {
        .output_format = grau ? JPEG_DECODE_OUT_FORMAT_GRAY
            : rgb565 ? JPEG_DECODE_OUT_FORMAT_RGB565 : JPEG_DECODE_OUT_FORMAT_YUV444,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,
    };
    uint32_t n = 0;
    r = jpeg_decoder_process(dekoder, &dcfg, ein, laenge, aus, aus_n, &n);
    if (r != ESP_OK) goto ende;
    fertig(ziel, aus, info.width, info.height, zb, bpp);
ende:
    if (ein) heap_caps_free(ein);
    if (geliehen) esp32os_jpeg_platz_frei(geliehen, geliehen_n);
    else if (aus) heap_caps_free(aus);
    xSemaphoreGive(sperre);
    return r;
}

int esp32os_jpeg_dekodieren(const uint8_t *daten, uint32_t laenge, void *ziel,
                            void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t)) {
    return dekodieren(daten, laenge, ziel, fertig, 0);
}

int esp32os_jpeg_dekodieren_rgb565(const uint8_t *daten, uint32_t laenge, void *ziel,
                                 void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t)) {
    return dekodieren(daten, laenge, ziel, fertig, 1);
}
