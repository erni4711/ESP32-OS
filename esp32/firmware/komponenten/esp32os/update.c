// ESP32-OS: Updates über WLAN (U1, Auftrag 12.7). HTTPS mit
// Zertifikatsprüfung (ESP-IDF-Zertifikatsbündel – nie abgeschaltet),
// Weiterleitungen (GitHub leitet Release-Dateien auf einen anderen Rechner
// um), Abbild direkt in den zweiten ESP32-OS-Platz schreiben, SHA-256 beim
// Schreiben, esp_ota_end prüft das Abbild (Kopf, Chip, Prüfsumme). Erst
// dann wird der Platz als Startplatz gesetzt; startet die neue Version nicht
// sauber, nimmt der Bootloader die alte (Rollback, B0).

#include <stdbool.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include "esp_crt_bundle.h"
#include "esp_app_desc.h"
#include "esp_app_format.h"
#include "esp_netif.h"
#include "esp_http_client.h"
#include "esp_log.h"
#include "esp_ota_ops.h"
#include "esp_heap_caps.h"
#include "esp_partition.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "mbedtls/sha256.h"
#include "native_dns.h"

static const char *TAG = "update";
enum { NATIVE_GET_CANCELLED = -43, NATIVE_GET_READ_CHUNK = 8192, NATIVE_GET_READ_TIMEOUT_MS = 1000 };

// Flash-Sperre (flash_sperre.c): esp_ota_* lesen otadata bzw. das Abbild
// über abgebildeten Flash – nie gleichzeitig mit Schreiben anderer Tasks
void esp32os_flash_sperren(void);
void esp32os_flash_freigeben(void);

// Z59: Ziel einer Weiterleitung („Location“). ESP-IDF 5.5 lehnt relative
// Ziele („/xml/rss2“) bei HTTPS ab (nur „https://“ gilt) – die setzen wir
// selbst; ein Wechsel auf http:// bleibt verboten.
typedef struct {
    char ort[384];
} weiter_t;

static esp_err_t kopf_merken(esp_http_client_event_t *e) {
    if (e->event_id == HTTP_EVENT_ON_HEADER && e->user_data && e->header_key && e->header_value && strcasecmp(e->header_key, "Location") == 0) {
        weiter_t *w = e->user_data;
        // zu lang: nicht abgeschnitten folgen, sondern sauber scheitern
        if (strlen(e->header_value) >= sizeof w->ort) {
            w->ort[0] = 0;
        } else {
            strlcpy(w->ort, e->header_value, sizeof w->ort);
        }
    }
    return ESP_OK;
}

// Verbindung öffnen und Weiterleitungen folgen. Liefert den Griff (offen,
// Kopf gelesen) oder NULL; *status = HTTP-Status bzw. negativer Fehler.
static esp_http_client_handle_t oeffnen(
    const char *url, int json, const char *authorization, const char *ca, int64_t *laenge, int *status,
    int (*active)(void *), void *context, const char *hostname, const char *authority, bool no_redirect,
    int64_t ab) {
    esp_http_client_config_t c;
    memset(&c, 0, sizeof c);
    c.url = url;
    if (ca) c.cert_pem = ca;
    else c.crt_bundle_attach = esp_crt_bundle_attach;
    c.common_name = hostname;
    c.timeout_ms = 20000;
    c.user_agent = "ESP32-OS";
    c.buffer_size = 2048;
    c.buffer_size_tx = 1024;
    c.max_redirection_count = no_redirect ? 0 : 6;
    c.disable_auto_redirect = no_redirect;
    c.keep_alive_enable = false;
    weiter_t w;
    w.ort[0] = 0;
    c.event_handler = kopf_merken;
    c.user_data = &w;
    esp_http_client_handle_t h = esp_http_client_init(&c);
    if (!h) {
        *status = -1;
        return NULL;
    }
    if (authority) {
        esp_err_t r = esp_http_client_set_header(h, "Host", authority);
        char *stored = NULL;
        if (r == ESP_OK) r = esp_http_client_get_header(h, "Host", &stored);
        if (r != ESP_OK || !stored || strcmp(stored, authority) != 0) {
            *status = r == ESP_OK ? -1 : -(int)r;
            esp_http_client_cleanup(h);
            return NULL;
        }
    }
    if (authorization) {
        esp_err_t r = esp_http_client_set_header(h, "Authorization", authorization);
        if (r != ESP_OK) {
            *status = -(int)r;
            esp_http_client_cleanup(h);
            return NULL;
        }
    }
    if (authorization || no_redirect) {
        const char *accept = json == 2
            ? (authorization ? "image/jpeg, image/png" : "image/jpeg, image/png, image/gif")
            : "application/json";
        esp_err_t r = esp_http_client_set_header(h, "Accept", accept);
        if (r != ESP_OK) {
            *status = -(int)r;
            esp_http_client_cleanup(h);
            return NULL;
        }
    } else if (json) {
        esp_http_client_set_header(h, "Accept", "application/vnd.github+json");
    }
    if (ab > 0) {
        char bereich[32];
        snprintf(bereich, sizeof bereich, "bytes=%ld-", (long)ab);
        esp_err_t r = esp_http_client_set_header(h, "Range", bereich);
        if (r != ESP_OK) {
            *status = -(int)r;
            esp_http_client_cleanup(h);
            return NULL;
        }
    }
    for (int i = 0; i < 7; i++) {
        if (active && !active(context)) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_cleanup(h);
            return NULL;
        }
        esp_err_t r = esp_http_client_open(h, 0);
        if (r != ESP_OK) {
            ESP_LOGW(TAG, "Verbindung fehlgeschlagen: %s", esp_err_to_name(r));
            *status = -(int)r;
            esp_http_client_cleanup(h);
            return NULL;
        }
        if (active && !active(context)) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NULL;
        }
        *laenge = esp_http_client_fetch_headers(h);
        if (active && !active(context)) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NULL;
        }
        if (*laenge < 0) {
            *status = (int)*laenge;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NULL;
        }
        *status = esp_http_client_get_status_code(h);
        if (!no_redirect && (*status == 301 || *status == 302 || *status == 303 || *status == 307 || *status == 308)) {
            esp_err_t r = esp_http_client_set_redirection(h);
            if (r != ESP_OK && w.ort[0] == '/' && w.ort[1] != '/') {
                r = esp_http_client_set_url(h, w.ort);
            }
            if (r != ESP_OK) {
                ESP_LOGW(TAG, "Weiterleitung nicht möglich: %s", esp_err_to_name(r));
                *status = -(int)r;
                esp_http_client_cleanup(h);
                return NULL;
            }
            w.ort[0] = 0;
            esp_http_client_close(h);
            continue;
        }
        // w liegt auf diesem Stapel: danach keine Kopf-Ereignisse mehr dorthin
        esp_http_client_set_user_data(h, NULL);
        return h;
    }
    *status = -2;
    esp_http_client_cleanup(h);
    return NULL;
}

// Text holen (JSON der Release-Abfrage, Prüfsummendatei). Rückgabe: Länge
// (≥ 0) oder negativer Fehler; *status = HTTP-Status. Z21: passt die Antwort
// nicht in den Puffer, kommt ESP32OS_ZU_GROSS statt eines still
// abgeschnittenen Textes. Reisst die Verbindung mitten in der Antwort ab,
// ist das ebenfalls ein Fehler (sonst hiess es „für dieses Gerät gibt es noch
// kein Update“).
#define ESP32OS_ZU_GROSS (-0x7F01)
int esp32os_https_text(const char *url, int json, char *puffer, int max, int *status) {
    int64_t laenge = 0;
    esp_http_client_handle_t h = oeffnen(url, json, NULL, NULL, &laenge, status, NULL, NULL, NULL, NULL, false, 0);
    if (!h) return *status < 0 ? *status : -1;
    int n = 0, k = 1;
    // 0 = vollständig (auch ohne Längenangabe, wenn der Server schliesst)
    while (n < max - 1 && (k = esp_http_client_read(h, puffer + n, max - 1 - n)) > 0) n += k;
    puffer[n] = 0;
    if (k < 0) {
        ESP_LOGW(TAG, "Antwort unvollständig: %d Byte (%d)", n, k);
        n = k;
    } else if (n >= max - 1) {
        char rest;
        if (esp_http_client_read(h, &rest, 1) > 0) n = ESP32OS_ZU_GROSS;
    }
    esp_http_client_close(h);
    esp_http_client_cleanup(h);
    return n;
}

// `target` remains alive until the returned client has been cleaned up.
static esp_http_client_handle_t native_open(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary,
    int *status, int64_t *length, native_http_target *target, int (*active)(void *), void *context,
    bool authenticated) {
    if (!url || (strncmp(url, "https://", 8) != 0 && !(allow_http && strncmp(url, "http://", 7) == 0)) ||
        (authenticated && (!authorization || strncmp(authorization, "Bearer ", 7) != 0 || !authorization[7])) ||
        (!authenticated && authorization) || !status || !length || !target)
        return NULL;
#if CONFIG_LOG_MAXIMUM_LEVEL > 3
    ESP_LOGE(TAG, "Native HTTP disabled: ESP-IDF debug logging can expose request secrets");
    *status = -34;
    return NULL;
#endif
    if (authenticated) {
        for (const unsigned char *token = (const unsigned char *)authorization + 7; *token; token++) {
            if (*token <= 0x20 || *token > 0x7E) { *status = -1; return NULL; }
        }
    }
    if (active && !active(context)) { *status = NATIVE_GET_CANCELLED; return NULL; }
    const char *hostname = NULL;
    const char *authority = NULL;
    if (active) {
        int result = native_http_resolve_target(url, target, active, context);
        if (result != 0) { *status = result; return NULL; }
        url = target->url;
        hostname = target->hostname;
        authority = target->authority;
    }
    esp_http_client_handle_t h = oeffnen(url, binary ? 2 : 0, authorization, ca, length, status,
                                         active, context, hostname, authority, true, 0);
    if (h && active && esp_http_client_set_timeout_ms(h, NATIVE_GET_READ_TIMEOUT_MS) != ESP_OK) {
        *status = -1;
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return NULL;
    }
    return h;
}

static esp_http_client_handle_t bearer_open(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary,
    int *status, int64_t *length, native_http_target *target, int (*active)(void *), void *context) {
    return native_open(url, authorization, ca, allow_http, binary, status, length, target, active, context, true);
}

static int bearer_read(esp_http_client_handle_t h, char *buffer, int length,
                       int (*active)(void *), void *context) {
    int result;
    do {
        if (active && !active(context)) return NATIVE_GET_CANCELLED;
        result = esp_http_client_read(h, buffer, length);
        if (active && !active(context)) return NATIVE_GET_CANCELLED;
    } while (active && result == -ESP_ERR_HTTP_EAGAIN);
    return result;
}

// Authenticated state requests never follow redirects, so an Authorization
// header cannot be forwarded to a different host.
static int bearer_text(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary, char *puffer, int max,
    int *status, int (*active)(void *), void *context) {
    if (!puffer || max < 2 || !status) return -1;
    *status = -1;
    native_http_target target;
    int64_t laenge = 0;
    esp_http_client_handle_t h = bearer_open(url, authorization, ca, allow_http, binary,
                                            status, &laenge, &target, active, context);
    if (!h) return *status < 0 ? *status : -1;
    if (active && !active(context)) {
        *status = NATIVE_GET_CANCELLED;
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return NATIVE_GET_CANCELLED;
    }
    if (laenge >= max) {
        *status = -3;
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return -3;
    }
    int n = 0;
    while (n < max - 1) {
        if (active && !active(context)) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NATIVE_GET_CANCELLED;
        }
        int capacity = max - 1 - n;
        if (active && capacity > NATIVE_GET_READ_CHUNK) capacity = NATIVE_GET_READ_CHUNK;
        int k = bearer_read(h, puffer + n, capacity, active, context);
        if (k == NATIVE_GET_CANCELLED) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NATIVE_GET_CANCELLED;
        }
        if (k < 0) {
            *status = -1;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return -1;
        }
        if (k == 0) break;
        n += k;
    }
    if (n == max - 1) {
        char extra;
        int extra_read = bearer_read(h, &extra, 1, active, context);
        if (extra_read == NATIVE_GET_CANCELLED) {
            *status = NATIVE_GET_CANCELLED;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return NATIVE_GET_CANCELLED;
        }
        if (extra_read != 0) {
            *status = extra_read > 0 ? -3 : -1;
            esp_http_client_close(h);
            esp_http_client_cleanup(h);
            return *status;
        }
    }
    if (!esp_http_client_is_complete_data_received(h)) {
        *status = -1;
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return -1;
    }
    puffer[n] = 0;
    esp_http_client_close(h);
    esp_http_client_cleanup(h);
    return n;
}

int esp32os_https_bearer_text(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary, char *puffer, int max,
    int *status) {
    return bearer_text(url, authorization, ca, allow_http, binary, puffer, max, status, NULL, NULL);
}

int esp32os_https_bearer_controlled(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary, char *puffer, int max,
    int *status, int (*active)(void *), void *context) {
    if (!active) return -1;
    return bearer_text(url, authorization, ca, allow_http, binary, puffer, max, status, active, context);
}

// Internal worker interface: callbacks are synchronous and must not retain
// the buffer. Data already delivered may precede an error or cancellation.
static int native_http_stream(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary, int max,
    int *status, int (*active)(void *), int (*headers)(void *, int, int64_t),
    int (*data)(void *, const void *, int), void *context, bool authenticated) {
    if (!status || !active || !headers || !data || max < 1) return -1;
    *status = -1;
    native_http_target target;
    int64_t length = 0;
    esp_http_client_handle_t h = native_open(url, authorization, ca, allow_http, binary,
                                            status, &length, &target, active, context, authenticated);
    if (!h) return *status < 0 ? *status : -1;

    int result = 0;
    if (!active(context)) result = NATIVE_GET_CANCELLED;
    else if (*status < 100 || *status > 599) result = -1;
    else if (length > max) result = -3;
    else {
        result = headers(context, *status, length);
        if (result > 0) result = -1;
    }
    char buffer[2048];
    int total = 0;
    while (result == 0) {
        if (!active(context)) { result = NATIVE_GET_CANCELLED; break; }
        int capacity = max - total;
        if (capacity > (int)sizeof(buffer)) capacity = sizeof(buffer);
        if (capacity == 0) capacity = 1;
        int n = bearer_read(h, buffer, capacity, active, context);
        if (n == NATIVE_GET_CANCELLED) { result = NATIVE_GET_CANCELLED; break; }
        if (n < 0 || n > capacity) { result = -1; break; }
        if (n == 0) {
            if (!esp_http_client_is_complete_data_received(h)) result = -1;
            break;
        }
        if (total == max) { result = -3; break; }
        result = data(context, buffer, n);
        if (result > 0) result = -1;
        total += n;
    }
    if (result < 0) *status = result;
    esp_http_client_close(h);
    esp_http_client_cleanup(h);
    return result;
}

int esp32os_https_bearer_stream(
    const char *url, const char *authorization, const char *ca, int allow_http, int binary, int max,
    int *status, int (*active)(void *), int (*headers)(void *, int, int64_t),
    int (*data)(void *, const void *, int), void *context) {
    return native_http_stream(url, authorization, ca, allow_http, binary, max, status,
                              active, headers, data, context, true);
}

int esp32os_https_public_stream(
    const char *url, const char *ca, int allow_http, int binary, int max,
    int *status, int (*active)(void *), int (*headers)(void *, int, int64_t),
    int (*data)(void *, const void *, int), void *context) {
    return native_http_stream(url, NULL, ca, allow_http, binary, max, status,
                              active, headers, data, context, false);
}

// ---- Schreib-Task: Flash löschen/schreiben verlangt einen Stapel im
// internen RAM (cache_utils.c: esp_task_stack_is_sane_cache_disabled).
// Programme und der Update-Faden laufen mit Stapel im PSRAM – darum führt
// ein kleiner Task mit internem Stapel die OTA-Aufrufe aus.
enum { OTA_ANFANG, OTA_SCHREIBEN, OTA_ENDE, OTA_ABBRUCH, OTA_STOPP, OTA_KOPF_LOESCHEN, OTA_KOPF_LESEN };
typedef struct {
    int befehl;
    const esp_partition_t *p;
    const void *daten;
    size_t n;
    esp_ota_handle_t ota;
    esp_err_t ergebnis;
    int startplatz;      /* OTA_ENDE: auch Startplatz setzen (Firmware-Update) */
    int startplatz_unveraendert; /* OTA push: don't override another boot request */
    unsigned char kopf;  /* OTA_KOPF_LESEN: erstes Byte */
    char *fassung;       /* OTA_KOPF_LESEN: die 16 Byte nach der Beschreibung */
} ota_auftrag_t;
static QueueHandle_t ota_schlange;
static SemaphoreHandle_t ota_fertig;

/* Köpfe des Abbilds und seines ersten Teils, dann die Beschreibung */
#define FASSUNG_AB (sizeof(esp_image_header_t) + sizeof(esp_image_segment_header_t) + sizeof(esp_app_desc_t))

static int gleiches_board(const esp_partition_t *p, int startplatz) {
    esp_app_desc_t neu;
    if (esp_ota_get_partition_description(p, &neu) != ESP_OK) return 0;
    const esp_app_desc_t *ich = esp_app_get_description();
    if (strncmp(neu.version, ich->version, sizeof neu.version) == 0) return 1;
    /* Existing LCD-X game images used the old Waveshare identity. */
    if (!startplatz
        && (strcmp(p->label, "doomapp") == 0 || strcmp(p->label, "quakeapp") == 0)
        && strncmp(ich->version, "esp32os-lcd-x-hati-12m", sizeof ich->version) == 0
        && strncmp(neu.version, "esp32os-waveshare", sizeof neu.version) == 0) return 1;
    ESP_LOGW(TAG, "Abbild für ein anderes Board: „%.32s“, dieses Board „%.32s“", neu.version, ich->version);
    return 0;
}

static void ota_schreiber(void *arg) {
    (void)arg;
    for (;;) {
        ota_auftrag_t *a;
        if (xQueueReceive(ota_schlange, &a, portMAX_DELAY) != pdTRUE) continue;
        int stopp = a->befehl == OTA_STOPP;
        esp32os_flash_sperren();
        switch (a->befehl) {
        /* Z21: stückweise löschen (je Schreibauftrag) statt den ganzen
         * Bildbereich am Stück – die Flash-Sperre hielt sonst NVS, /daten
         * und mmap-Leser 10–30 s an */
        case OTA_ANFANG: a->ergebnis = esp_ota_begin(a->p, OTA_WITH_SEQUENTIAL_WRITES, &a->ota); break;
        case OTA_SCHREIBEN: a->ergebnis = esp_ota_write(a->ota, a->daten, a->n); break;
        case OTA_ENDE:
            a->ergebnis = esp_ota_end(a->ota);
            // Board-Kennung (06.12.): die Projektversion jedes Abbilds ist
            // „esp32os-waveshare“ bzw. „esp32os-guition“ (sdkconfig.defaults*)
            // – ein Abbild eines anderen Boards wird nie installiert, auch
            // wenn Name und Prüfsumme stimmen
            if (a->ergebnis == ESP_OK && !gleiches_board(a->p, a->startplatz)) a->ergebnis = ESP_ERR_INVALID_VERSION;
            if (a->ergebnis == ESP_OK && a->startplatz_unveraendert) {
                const esp_partition_t *boot = esp_ota_get_boot_partition();
                const esp_partition_t *running = esp_ota_get_running_partition();
                if (!boot || !running || boot->address != running->address)
                    a->ergebnis = ESP_ERR_INVALID_STATE;
            }
            // D3: Spiele-Abbilder (App-Store) werden nur geschrieben, nicht
            // zum Startplatz
            if (a->ergebnis == ESP_OK && a->startplatz) a->ergebnis = esp_ota_set_boot_partition(a->p);
            break;
        case OTA_ABBRUCH: a->ergebnis = esp_ota_abort(a->ota); break;
        case OTA_KOPF_LOESCHEN: a->ergebnis = esp_partition_erase_range(a->p, 0, 4096); break;
        case OTA_KOPF_LESEN:
            a->ergebnis = esp_partition_read(a->p, 0, &a->kopf, 1);
            if (a->ergebnis == ESP_OK && a->fassung)
                a->ergebnis = esp_partition_read(a->p, FASSUNG_AB, a->fassung, 16);
            break;
        default: a->ergebnis = ESP_OK; break;
        }
        esp32os_flash_freigeben();
        xSemaphoreGive(ota_fertig);
        if (stopp) vTaskDelete(NULL);
    }
}

/* Eine Sperre für alle Nutzer des Schreib-Tasks (Update, App-Store:
 * Schreiben, Kopf löschen/lesen) – sonst liefen zwei Schreib-Tasks an
 * derselben Schlange und demselben Semaphor (Review Teil D). */
static SemaphoreHandle_t ota_sperre;
static StaticSemaphore_t ota_sperre_puffer;
static portMUX_TYPE ota_sperre_mux = portMUX_INITIALIZER_UNLOCKED;

static bool ota_sperren(TickType_t warten) {
    taskENTER_CRITICAL(&ota_sperre_mux);
    if (!ota_sperre) ota_sperre = xSemaphoreCreateMutexStatic(&ota_sperre_puffer);
    taskEXIT_CRITICAL(&ota_sperre_mux);
    return xSemaphoreTake(ota_sperre, warten) == pdTRUE;
}

static void ota_freigeben(void) { xSemaphoreGive(ota_sperre); }

int esp32os_boot_platz(char *aus, int n);

/* Ist `p` der Platz, aus dem beim nächsten Start gebootet wird? */
static bool ist_startplatz(const esp_partition_t *p) {
    char l[20];
    return esp32os_boot_platz(l, sizeof l) == 0 && strcmp(l, p->label) == 0;
}

static esp_err_t ota_ausfuehren(ota_auftrag_t *a) {
    xQueueSend(ota_schlange, &a, portMAX_DELAY);
    xSemaphoreTake(ota_fertig, portMAX_DELAY);
    return a->ergebnis;
}

static int ota_schreiber_starten(void) {
    if (!ota_schlange) ota_schlange = xQueueCreate(1, sizeof(ota_auftrag_t *));
    if (!ota_fertig) ota_fertig = xSemaphoreCreateBinary();
    if (!ota_schlange || !ota_fertig) return -1;
    // Stapel aus dem internen RAM (xTaskCreate ohne Caps)
    return xTaskCreate(ota_schreiber, "ota_schreiber", 3072, NULL, 5, NULL) == pdPASS ? 0 : -1;
}

typedef struct {
    ota_auftrag_t auftrag;
} ota_push_t;

/* The push receiver and release updater use the same writer and mutex. */
void *esp32os_ota_push_begin(size_t size) {
    if (size == 0 || !ota_sperren(0)) return NULL;
    const esp_partition_t *running = esp_ota_get_running_partition();
    const char *target = NULL;
    if (running && strcmp(running->label, "esp32os_a") == 0) target = "esp32os_b";
    if (running && strcmp(running->label, "esp32os_b") == 0) target = "esp32os_a";
    const esp_partition_t *partition = target
        ? esp_partition_find_first(ESP_PARTITION_TYPE_APP, ESP_PARTITION_SUBTYPE_ANY, target)
        : NULL;
    const esp_partition_t *otadata = esp_partition_find_first(
        ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_DATA_OTA, NULL);
    if (!partition || partition == running || size > partition->size
        || !otadata || otadata->address != 0x10000 || otadata->size != 0x2000
        || running->size != 0x7f0000 || partition->size != 0x7f0000
        || (strcmp(running->label, "esp32os_a") == 0
            ? running->address != 0x20000 || partition->address != 0x810000
                || running->subtype != ESP_PARTITION_SUBTYPE_APP_OTA_0 || partition->subtype != ESP_PARTITION_SUBTYPE_APP_OTA_1
            : running->address != 0x810000 || partition->address != 0x20000
                || running->subtype != ESP_PARTITION_SUBTYPE_APP_OTA_1 || partition->subtype != ESP_PARTITION_SUBTYPE_APP_OTA_0)) {
        ESP_LOGW(TAG, "OTA push: invalid running slot or image size");
        ota_freigeben();
        return NULL;
    }
    ota_push_t *push = calloc(1, sizeof(*push));
    if (!push || ota_schreiber_starten() != 0) {
        ESP_LOGE(TAG, "OTA push: could not start flash writer");
        free(push);
        ota_freigeben();
        return NULL;
    }
    push->auftrag.befehl = OTA_ANFANG;
    push->auftrag.p = partition;
    push->auftrag.n = size;
    push->auftrag.startplatz = 1;
    push->auftrag.startplatz_unveraendert = 1;
    esp_err_t result = ota_ausfuehren(&push->auftrag);
    if (result != ESP_OK) {
        ESP_LOGE(TAG, "OTA push: begin failed: %s", esp_err_to_name(result));
        push->auftrag.befehl = OTA_STOPP;
        ota_ausfuehren(&push->auftrag);
        free(push);
        ota_freigeben();
        return NULL;
    }
    return push;
}

int esp32os_ota_push_write(void *handle, const void *data, size_t size) {
    ota_push_t *push = handle;
    if (!push || !data || size == 0) return -1;
    push->auftrag.befehl = OTA_SCHREIBEN;
    push->auftrag.daten = data;
    push->auftrag.n = size;
    esp_err_t result = ota_ausfuehren(&push->auftrag);
    if (result != ESP_OK) ESP_LOGE(TAG, "OTA push: write failed: %s", esp_err_to_name(result));
    return result;
}

static void ota_push_stop(ota_push_t *push) {
    push->auftrag.befehl = OTA_STOPP;
    ota_ausfuehren(&push->auftrag);
    free(push);
    ota_freigeben();
}

int esp32os_ota_push_finish(void *handle) {
    ota_push_t *push = handle;
    if (!push) return -1;
    push->auftrag.befehl = OTA_ENDE;
    esp_err_t result = ota_ausfuehren(&push->auftrag);
    if (result != ESP_OK) ESP_LOGE(TAG, "OTA push: validation failed: %s", esp_err_to_name(result));
    ota_push_stop(push);
    return result;
}

void esp32os_ota_push_abort(void *handle) {
    ota_push_t *push = handle;
    if (!push) return;
    push->auftrag.befehl = OTA_ABBRUCH;
    esp_err_t result = ota_ausfuehren(&push->auftrag);
    if (result != ESP_OK) ESP_LOGE(TAG, "OTA push: abort failed: %s", esp_err_to_name(result));
    ota_push_stop(push);
}

typedef int (*fortschritt_t)(int, void *);
#define WACH_MS 500
// So lange darf der Server beim Abbild schweigen
#define STILL_US (20 * 1000000LL)

static bool wlan_verbunden(void) {
    esp_netif_ip_info_t ip;
    return esp_netif_get_ip_info(esp_netif_get_handle_from_ifkey("WIFI_STA_DEF"), &ip) == ESP_OK && ip.ip.addr != 0;
}

// Der Download des Abbilds riss nach `n` von `laenge` Byte ab: warten, bis das
// WLAN wieder da ist (höchstens 30 s), und den Rest verlangen, bis zu dreimal.
// Immer von der ersten Adresse aus: Das Ziel der Weiterleitung gilt bei GitHub
// nur kurze Zeit. NULL = ging nicht; *halt = abgebrochen.
static esp_http_client_handle_t weiterladen(const char *url, int64_t n, int64_t laenge,
                                            fortschritt_t fortschritt, void *kontext, int *halt) {
    for (int versuch = 1; versuch <= 3; versuch++) {
        for (int i = 0; i < 300 && (i < 10 || !wlan_verbunden()); i++) {
            vTaskDelay(pdMS_TO_TICKS(100));
            if ((*halt = fortschritt((int)(n * 100 / laenge), kontext))) return NULL;
        }
        int64_t rest = 0;
        int status = 0;
        esp_http_client_handle_t h = oeffnen(url, 0, NULL, NULL, &rest, &status, NULL, NULL, NULL, NULL, false, n);
        ESP_LOGW(TAG, "Abbild: weiter ab Byte %ld, Versuch %d: Status %d", (long)n, versuch, status);
        // nur genau der Rest: 200 hiesse von vorn
        if (h && status == 206 && rest == laenge - n) {
            esp_http_client_set_timeout_ms(h, WACH_MS);
            return h;
        }
        esp_http_client_cleanup(h);
    }
    return NULL;
}

// Abbild in den App-Platz `label` laden. `sha` = erwartete SHA-256 (32
// Byte). fortschritt(prozent, kontext) wird nach jedem Block gerufen und
// mindestens alle WACH_MS, auch wenn nichts kommt: Das Fenster bleibt
// bedienbar. Ungleich 0 bricht ab.
// Rückgabe 0 = geschrieben, geprüft, Startplatz gesetzt; sonst Fehler:
// -1 Platz fehlt, -2 Verbindung, -3 Länge, -4 Prüfsumme, -5 abgebrochen,
// sonst esp_err_t.
static int bild_von_url(const char *url, const char *label, const unsigned char *sha,
                        fortschritt_t fortschritt, void *kontext, int startplatz) {
    const esp_partition_t *p = esp_partition_find_first(ESP_PARTITION_TYPE_APP, ESP_PARTITION_SUBTYPE_ANY, label);
    if (!p) return -1;
    if (p == esp_ota_get_running_partition()) return -1;
    // App-Abbild (ohne Startplatz-Wechsel) nie in den Startplatz schreiben
    if (!startplatz && ist_startplatz(p)) return -1;
    int64_t laenge = 0;
    int status = 0;
    esp_http_client_handle_t h = oeffnen(url, 0, NULL, NULL, &laenge, &status, NULL, NULL, NULL, NULL, false, 0);
    if (!h) return -2;
    if (status != 200 || laenge <= 0 || laenge > (int64_t)p->size) {
        ESP_LOGW(TAG, "Abbild: Status %d, Länge %lld (Platz %lu)", status, (long long)laenge, (unsigned long)p->size);
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return -3;
    }
    // Puffer im PSRAM (esp_flash kopiert über einen eigenen Puffer)
    char *puffer = heap_caps_malloc(4096, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
    if (!puffer || ota_schreiber_starten() != 0) {
        free(puffer);
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return ESP_ERR_NO_MEM;
    }
    ota_auftrag_t a = { .befehl = OTA_ANFANG, .p = p, .n = (size_t)laenge, .startplatz = startplatz };
    esp_err_t r = ota_ausfuehren(&a);
    if (r != ESP_OK) {
        a.befehl = OTA_STOPP;
        ota_ausfuehren(&a);
        free(puffer);
        esp_http_client_close(h);
        esp_http_client_cleanup(h);
        return r;
    }
    mbedtls_sha256_context s;
    mbedtls_sha256_init(&s);
    mbedtls_sha256_starts(&s, 0);
    int64_t n = 0;
    int64_t zuletzt = esp_timer_get_time();
    int fehler = 0;
    esp_http_client_set_timeout_ms(h, WACH_MS);
    for (;;) {
        if (fortschritt((int)(n * 100 / laenge), kontext)) {
            fehler = -5;
            break;
        }
        if (n >= laenge) break;
        int k = esp_http_client_read(h, puffer, 4096);
        if (k == -ESP_ERR_HTTP_EAGAIN && esp_timer_get_time() - zuletzt < STILL_US) continue;
        if (k <= 0) {
            int halt = 0;
            esp_http_client_cleanup(h);
            h = weiterladen(url, n, laenge, fortschritt, kontext, &halt);
            if (halt) fehler = -5;
            if (!h) break;
            zuletzt = esp_timer_get_time();
            continue;
        }
        zuletzt = esp_timer_get_time();
        mbedtls_sha256_update(&s, (const unsigned char *)puffer, k);
        a.befehl = OTA_SCHREIBEN;
        a.daten = puffer;
        a.n = (size_t)k;
        r = ota_ausfuehren(&a);
        if (r != ESP_OK) break;
        n += k;
    }
    esp_http_client_cleanup(h);
    free(puffer);
    unsigned char ist[32];
    mbedtls_sha256_finish(&s, ist);
    mbedtls_sha256_free(&s);
    if (fehler) {
        ESP_LOGI(TAG, "Abbild: abgebrochen nach %lld von %lld Byte", (long long)n, (long long)laenge);
    } else if (r != ESP_OK || n != laenge) {
        ESP_LOGW(TAG, "Abbild unvollständig: %lld von %lld Byte (%s)", (long long)n, (long long)laenge, esp_err_to_name(r));
        fehler = r != ESP_OK ? r : -3;
    } else if (memcmp(ist, sha, 32) != 0) {
        ESP_LOGW(TAG, "Prüfsumme des Abbilds stimmt nicht");
        fehler = -4;
    }
    if (fehler) {
        a.befehl = OTA_ABBRUCH;
        ota_ausfuehren(&a);
    } else {
        // esp_ota_end prüft das Abbild (Kopf, Chip, Prüfsumme), dann Startplatz
        a.befehl = OTA_ENDE;
        r = ota_ausfuehren(&a);
        if (r != ESP_OK) {
            ESP_LOGW(TAG, "Abbild ungültig: %s", esp_err_to_name(r));
            fehler = r;
        }
    }
    // App-Store: ein halb geschriebenes Abbild darf nicht als installiert
    // gelten (erstes Byte 0xE9 stünde schon da) – Kopf löschen
    if (fehler && !startplatz) {
        a.befehl = OTA_KOPF_LOESCHEN;
        ota_ausfuehren(&a);
    }
    a.befehl = OTA_STOPP;
    ota_ausfuehren(&a);
    if (fehler) return fehler;
    ESP_LOGI(TAG, "Abbild %lld Byte in %s geschrieben, geprüft%s", (long long)n, label, startplatz ? ", Startplatz gesetzt" : "");
    return 0;
}

int esp32os_bild_von_url(const char *url, const char *label, const unsigned char *sha,
                         fortschritt_t fortschritt, void *kontext, int startplatz) {
    ota_sperren(portMAX_DELAY);
    int r = bild_von_url(url, label, sha, fortschritt, kontext, startplatz);
    ota_freigeben();
    return r;
}

/* Update der Firmware: Abbild schreiben und als Startplatz setzen. */
int esp32os_ota_von_url(const char *url, const char *label, const unsigned char *sha,
                        fortschritt_t fortschritt, void *kontext) {
    return esp32os_bild_von_url(url, label, sha, fortschritt, kontext, 1);
}

/* D3: Kopf eines App-Abbilds löschen (App-Store „Entfernen“): ohne gültigen
 * Kopf startet es nicht und gilt als nicht installiert. Nie der laufende
 * Platz. 0 = ok. */
static int kopf_auftrag(const esp_partition_t *p, int befehl, unsigned char *kopf, char *fassung) {
    if (ota_schreiber_starten() != 0) return -1;
    ota_auftrag_t a = { .befehl = befehl, .p = p, .fassung = fassung };
    esp_err_t r = ota_ausfuehren(&a);
    if (kopf) *kopf = a.kopf;
    ota_auftrag_t stopp = { .befehl = OTA_STOPP };
    ota_ausfuehren(&stopp);
    return r == ESP_OK ? 0 : (int)r;
}

int esp32os_bild_loeschen(const char *label) {
    const esp_partition_t *p = esp_partition_find_first(ESP_PARTITION_TYPE_APP, ESP_PARTITION_SUBTYPE_ANY, label);
    if (!p) return -1;
    if (p == esp_ota_get_running_partition() || ist_startplatz(p)) return -1;
    // Flash nur aus dem Schreib-Task (interner Stapel, Flash gesperrt)
    ota_sperren(portMAX_DELAY);
    int r = kopf_auftrag(p, OTA_KOPF_LOESCHEN, NULL, NULL);
    ota_freigeben();
    return r;
}

/* D3: liegt ein Abbild im Platz? (erstes Byte 0xE9 = ESP-Abbild) – 1 ja,
 * 0 nein, -1 Platz fehlt. K287: `fassung` (16 Byte, NULL: nicht gefragt)
 * bekommt, was in firmware/src/lib.rs als FASSUNG steht. */
int esp32os_bild_vorhanden(const char *label, char *fassung) {
    const esp_partition_t *p = esp_partition_find_first(ESP_PARTITION_TYPE_APP, ESP_PARTITION_SUBTYPE_ANY, label);
    if (!p) return -1;
    unsigned char b = 0;
    // läuft gerade ein Update/Download: unbekannt statt warten
    if (!ota_sperren(0)) return -1;
    int r = kopf_auftrag(p, OTA_KOPF_LESEN, &b, fassung);
    ota_freigeben();
    if (r != 0) return -1;
    return b == 0xE9 ? 1 : 0;
}

// ---- Startplatz abfragen: esp_ota_get_boot_partition liest otadata über
// mmap (Cache wird gesperrt) – nur mit internem Stapel erlaubt. Für Aufrufer
// mit PSRAM-Stapel (Programme, Update-Faden) in einem kurzlebigen Task.
typedef struct {
    const esp_partition_t *p;
    SemaphoreHandle_t fertig;
} boot_abfrage_t;

static void boot_abfrage(void *arg) {
    boot_abfrage_t *b = arg;
    esp32os_flash_sperren();
    b->p = esp_ota_get_boot_partition();
    esp32os_flash_freigeben();
    xSemaphoreGive(b->fertig);
    vTaskDelete(NULL);
}

int esp32os_boot_platz(char *aus, int n) {
    boot_abfrage_t b = { NULL, xSemaphoreCreateBinary() };
    if (!b.fertig || n <= 0) return -1;
    if (xTaskCreate(boot_abfrage, "boot_abfrage", 3072, &b, 5, NULL) != pdPASS) {
        vSemaphoreDelete(b.fertig);
        return -1;
    }
    xSemaphoreTake(b.fertig, portMAX_DELAY);
    vSemaphoreDelete(b.fertig);
    strncpy(aus, b.p ? b.p->label : "?", (size_t)n - 1);
    aus[n - 1] = 0;
    return b.p ? 0 : -1;
}
