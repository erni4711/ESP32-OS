// ESP32-OS: Hardware-JPEG-Dekoder des ESP32-P4 (esp_driver_jpeg) für den
// Bildbetrachter (P2). Legacy-Ausgabe YUV444, native Apps RGB565
// (Graustufen: 1 Byte). Bei YUV444 rechnet Rust nach RGB mit vollem
// JFIF-Bereich um – die Farbumrechnung der
// DMA2D-Einheit (BT.601/709) rechnet mit TV-Bereich und übersättigt.
// Nur Baseline-JPEG: der Treiber lehnt progressive Bilder ab (kein SOF0).

#include <stdbool.h>
#include <string.h>
#include "driver/jpeg_decode.h"
#include "driver/jpeg_encode.h"
#include "hal/efuse_hal.h"
#include "esp_cache.h"
#include "esp_private/esp_cache_private.h"
#include "esp_heap_caps.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"

static jpeg_decoder_handle_t dekoder;
static SemaphoreHandle_t sperre;

static int ausrichten(int v, int a) { return (v + a - 1) / a * a; }

// K351: Ist Breite · Höhe nicht durch 8 teilbar (500 × 333), lehnt der Treiber
// das Bild ab, und die Software rechnete bis 0,8 s daran. Im Bild stehen immer
// ganze MCUs: Mit deren Massen im Kopf dekodiert die Einheit dieselben Daten,
// der Rand rechts und unten wird nachher nicht gelesen.
static bool masse_setzen(uint8_t *d, uint32_t n, uint32_t w, uint32_t h, bool grau) {
    uint32_t i = 2;
    while (i + 13 <= n) {
        if (d[i] != 0xFF) return false;
        uint8_t m = d[i + 1];
        if (m == 0xFF) { i++; continue; }
        if (m == 0xC0) {
            // (ein graues Bild mit anderem Raster zählt der Treiber falsch)
            if (grau && d[i + 11] != 0x11) return false;
            d[i + 5] = h >> 8; d[i + 6] = h & 0xFF;
            d[i + 7] = w >> 8; d[i + 8] = w & 0xFF;
            return true;
        }
        i += 2 + ((uint32_t)d[i + 2] << 8 | d[i + 3]);
    }
    return false;
}

// Aus dem Speicher der Programme (firmware/src/jpeg.rs). Er kommt zuerst dran:
// Beim Start des Guition blieben dem Heap des Systems sonst für 0,2 s nur
// noch 141 KB, während das WLAN startet (26.12.)
void *esp32os_jpeg_platz(size_t n);
void esp32os_jpeg_platz_frei(void *p, size_t n);

// Dekodiert `daten` und ruft für das Ergebnis `fertig(ziel, bytes, breite,
// hoehe, zeilenbreite, bytes_je_pixel)` auf (YUV: 3 = YUV444 gepackt, 1 = grau,
// 2 = 4:2:0 mit 1,5 Byte, nur auf Wunsch (`dicht`); RGB565-Einstieg: 2 Byte;
// Zeilen mit `zeilenbreite` Pixeln). Rückgabe: 0 ok, sonst ESP-Fehlercode
// (progressive JPEGs: kein SOF0 → ESP_ERR_NOT_FOUND/NOT_SUPPORTED).
// RGB565 wird separat gewünscht, damit dichte YUV-Ausgabe nicht als RGB565
// fehlinterpretiert wird.
static int dekodieren(const uint8_t *daten, uint32_t laenge, bool dicht, bool rgb565, void *ziel,
                      void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t)) {
    // Z21: Sperre atomar anlegen – zwei Programme, die gleichzeitig ihr
    // erstes JPEG dekodierten, legten sonst je eine eigene Sperre (und danach
    // je einen Dekoder) an und nutzten die Einheit gleichzeitig
    if (__atomic_load_n(&sperre, __ATOMIC_ACQUIRE) == NULL) {
        SemaphoreHandle_t s = xSemaphoreCreateMutex();
        if (s == NULL) return ESP_ERR_NO_MEM;
        SemaphoreHandle_t leer = NULL;
        if (!__atomic_compare_exchange_n(&sperre, &leer, s, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            vSemaphoreDelete(s);
        }
    }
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
    // 4:2:0 so, wie es im JPEG steht: 1,5 statt 3 Byte je Punkt (2 steht für
    // „zwei Zeilen teilen sich die Farbe“). Die Lage der Farben ist nur an
    // Chips vor v3.0 gemessen, neuere nehmen den weiten Weg
    dicht = !rgb565 && dicht && info.sample_method == JPEG_DOWN_SAMPLING_YUV420 && efuse_hal_chip_revision() < 300;
    int bpp = grau ? 1 : rgb565 ? 2 : dicht ? 2 : 3;
    jpeg_decode_memory_alloc_cfg_t ein_cfg = {.buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER};
    size_t ein_n = 0, aus_n = 0, linie = 0;
    ein = jpeg_alloc_decoder_mem(laenge, &ein_cfg, &ein_n);
    // wie jpeg_alloc_decoder_mem, aber ohne den Puffer (bis 2,8 MB) zu leeren:
    // Die Einheit beschreibt ihn ganz, gelesen wird er nur, wenn sie fertig ist
    r = esp_cache_get_alignment(MALLOC_CAP_SPIRAM, &linie);
    if (r != ESP_OK) goto ende;
    aus_n = ((size_t)zb * zh * (dicht ? 3 : 2 * bpp) / 2 + linie - 1) / linie * linie;
    geliehen_n = aus_n + linie;
    geliehen = esp32os_jpeg_platz(geliehen_n);
    if (geliehen) aus = (uint8_t *)(((uintptr_t)geliehen + linie - 1) / linie * linie);
    else aus = heap_caps_aligned_alloc(linie, aus_n, MALLOC_CAP_SPIRAM);
    if (ein == NULL || aus == NULL) { r = ESP_ERR_NO_MEM; goto ende; }
    memcpy(ein, daten, laenge);
    if (info.width * info.height % 8 != 0 && !masse_setzen(ein, laenge, zb, zh, grau)) { r = ESP_ERR_NOT_SUPPORTED; goto ende; }
    jpeg_decode_cfg_t dcfg = {
        .output_format = grau ? JPEG_DECODE_OUT_FORMAT_GRAY
            : rgb565 ? JPEG_DECODE_OUT_FORMAT_RGB565
            : dicht ? JPEG_DECODE_OUT_FORMAT_YUV420 : JPEG_DECODE_OUT_FORMAT_YUV444,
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

int esp32os_jpeg_dekodieren(const uint8_t *daten, uint32_t laenge, bool dicht, void *ziel,
                            void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t)) {
    return dekodieren(daten, laenge, dicht, false, ziel, fertig);
}

int esp32os_jpeg_dekodieren_rgb565(const uint8_t *daten, uint32_t laenge, void *ziel,
                                 void (*fertig)(void *, const uint8_t *, uint32_t, uint32_t, uint32_t, uint32_t)) {
    return dekodieren(daten, laenge, false, true, ziel, fertig);
}

void esp32os_jpeg_ausgabe_frei(void *p) {
    if (p) heap_caps_free(p);
}

int esp32os_jpeg_kodieren_rgb565(const uint8_t *pixel, uint32_t breite, uint32_t hoehe,
                                 uint8_t qualitaet, uint8_t **ausgabe, uint32_t *laenge) {
    if (!pixel || !ausgabe || !laenge || breite == 0 || hoehe == 0 ||
        qualitaet == 0 || qualitaet > 100) return ESP_ERR_INVALID_ARG;
    *ausgabe = NULL;
    *laenge = 0;
    if (__atomic_load_n(&sperre, __ATOMIC_ACQUIRE) == NULL) {
        SemaphoreHandle_t s = xSemaphoreCreateMutex();
        if (s == NULL) return ESP_ERR_NO_MEM;
        SemaphoreHandle_t leer = NULL;
        if (!__atomic_compare_exchange_n(&sperre, &leer, s, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) {
            vSemaphoreDelete(s);
        }
    }
    xSemaphoreTake(sperre, portMAX_DELAY);
    uint8_t *ziel = NULL;
    jpeg_encoder_handle_t encoder = NULL;
    int r = ESP_OK;
    const size_t eingabe = (size_t)breite * hoehe * 2;
    if (eingabe / 2 != (size_t)breite * hoehe) { r = ESP_ERR_INVALID_ARG; goto ende; }
    jpeg_encode_memory_alloc_cfg_t speicher = {.buffer_direction = JPEG_ENC_ALLOC_OUTPUT_BUFFER};
    size_t kapazitaet = 0;
    size_t ausgabe_groesse = eingabe > 1024 * 1024 ? 1024 * 1024 : eingabe;
    ziel = jpeg_alloc_encoder_mem(ausgabe_groesse, &speicher, &kapazitaet);
    if (!ziel) { r = ESP_ERR_NO_MEM; goto ende; }
    // calloc hinterlässt ggf. schmutzige Cache-Zeilen, die DMA-Ausgabe überschreiben können.
    r = esp_cache_msync(ziel, kapazitaet, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
    if (r != ESP_OK) goto ende;
    jpeg_encode_engine_cfg_t motor = {.intr_priority = 0, .timeout_ms = 2000};
    r = jpeg_new_encoder_engine(&motor, &encoder);
    if (r != ESP_OK) { r += 1000; goto ende; }
    jpeg_encode_cfg_t cfg = {
        .height = hoehe,
        .width = breite,
        .src_type = JPEG_ENCODE_IN_FORMAT_RGB565,
        .sub_sample = JPEG_DOWN_SAMPLING_YUV420,
        .image_quality = qualitaet,
        .pixel_reverse = false,
    };
    uint32_t kodiert = 0;
    r = jpeg_encoder_process(encoder, &cfg, pixel, eingabe, ziel, kapazitaet, &kodiert);
    if (r != ESP_OK) { r += 2000; goto ende; }
    *ausgabe = ziel;
    *laenge = kodiert;
    ziel = NULL;
ende:
    if (encoder) jpeg_del_encoder_engine(encoder);
    if (ziel) heap_caps_free(ziel);
    xSemaphoreGive(sperre);
    return r;
}
