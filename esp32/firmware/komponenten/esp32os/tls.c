// Verschlüsselte Leitungen für Programme (`kern::netz::Sicher`), z. B. für
// Radiosender, die es nur über https gibt.
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include "esp_crt_bundle.h"
#include "esp_timer.h"
#include "esp_tls.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "mbedtls/ecp.h"
#include "p384.h"

#define FRIST_MS 8000

// Verbinden und Zertifikat prüfen; NULL = geht nicht. Danach wartet Lesen nie.
void *esp32os_tls_auf(const char *host, int port)
{
    esp_tls_cfg_t c = {.crt_bundle_attach = esp_crt_bundle_attach, .timeout_ms = FRIST_MS};
    esp_tls_t *t = esp_tls_init();
    if (!t) {
        return NULL;
    }
    int fd = -1;
    if (esp_tls_conn_new_sync(host, strlen(host), port, &c, t) != 1 || esp_tls_get_conn_sockfd(t, &fd) != ESP_OK ||
        fcntl(fd, F_SETFL, fcntl(fd, F_GETFL, 0) | O_NONBLOCK) < 0) {
        esp_tls_conn_destroy(t);
        return NULL;
    }
    return t;
}

static int ergebnis(ssize_t r)
{
    return r == ESP_TLS_ERR_SSL_WANT_READ || r == ESP_TLS_ERR_SSL_WANT_WRITE ? -1 : r < 0 ? -2 : (int)r;
}

// Anzahl Bytes, 0 = Gegenseite hat geschlossen, -1 = gerade nichts da, -2 = Fehler
int esp32os_tls_lesen(void *t, void *b, size_t n)
{
    return ergebnis(esp_tls_conn_read(t, b, n));
}

// Alles schicken; false = abgerissen
bool esp32os_tls_schreiben(void *t, const char *b, size_t n)
{
    for (int ms = 0; n > 0 && ms < FRIST_MS;) {
        int r = ergebnis(esp_tls_conn_write(t, b, n));
        if (r == -2) {
            return false;
        }
        if (r > 0) {
            b += r;
            n -= (size_t)r;
        } else {
            vTaskDelay(pdMS_TO_TICKS(10));
            ms += 10;
        }
    }
    return n == 0;
}

void esp32os_tls_zu(void *t)
{
    esp_tls_conn_destroy(t);
}

// ---------------------------------------------------------------------------
// Sitzungen wiederaufnehmen: Der erste Handschlag mit einem Rechner prüft die
// ganze Zertifikatskette, jeder weitere nimmt die Sitzung wieder auf (ein
// Hin und Her, keine Prüfung nötig). Gilt für alle, die über esp_tls
// verbinden: Browser, Wetter, Radio, Nachrichten.
#define SITZUNGEN 8
static struct sitzung {
    char wer[128]; // „rechner:port“, leer = frei
    esp_tls_client_session_t *s;
    int benutzt;
    int64_t zuletzt;
} sitzungen[SITZUNGEN];
static portMUX_TYPE sitzung_sperre = portMUX_INITIALIZER_UNLOCKED;

int __real_esp_tls_conn_new_sync(const char *host, int hostlen, int port, const esp_tls_cfg_t *cfg, esp_tls_t *tls);

// `s` für `wer` aufheben (NULL: die alte vergessen)
static void sitzung_legen(const char *wer, esp_tls_client_session_t *s)
{
    struct sitzung *ziel = NULL;
    taskENTER_CRITICAL(&sitzung_sperre);
    for (int i = 0; i < SITZUNGEN; i++) {
        struct sitzung *e = &sitzungen[i];
        if (strcmp(e->wer, wer) == 0) {
            ziel = e->benutzt == 0 ? e : NULL;
            break;
        }
        if (e->benutzt == 0 && (ziel == NULL || e->zuletzt < ziel->zuletzt)) {
            ziel = e;
        }
    }
    esp_tls_client_session_t *alt = s;
    if (ziel != NULL && (s != NULL || strcmp(ziel->wer, wer) == 0)) {
        alt = ziel->s;
        ziel->s = s;
        ziel->zuletzt = s != NULL ? esp_timer_get_time() : 0;
        strcpy(ziel->wer, s != NULL ? wer : "");
    }
    taskEXIT_CRITICAL(&sitzung_sperre);
    if (alt != NULL) {
        esp_tls_free_client_session(alt);
    }
}

int __wrap_esp_tls_conn_new_sync(const char *host, int hostlen, int port, const esp_tls_cfg_t *cfg, esp_tls_t *tls)
{
    char wer[sizeof sitzungen[0].wer];
    // nur wer das Zertifikat gegen den Rechnernamen prüft
    if (cfg == NULL || cfg->is_plain_tcp || cfg->crt_bundle_attach == NULL || cfg->skip_common_name || cfg->common_name != NULL ||
        cfg->client_session != NULL || hostlen <= 0 || hostlen > (int)sizeof wer - 8) {
        return __real_esp_tls_conn_new_sync(host, hostlen, port, cfg, tls);
    }
    snprintf(wer, sizeof wer, "%.*s:%d", hostlen, host, port);
    esp_tls_cfg_t c = *cfg;
    struct sitzung *e = NULL;
    taskENTER_CRITICAL(&sitzung_sperre);
    for (int i = 0; i < SITZUNGEN && e == NULL; i++) {
        if (strcmp(sitzungen[i].wer, wer) == 0) {
            e = &sitzungen[i];
            e->benutzt++;
            e->zuletzt = esp_timer_get_time();
            c.client_session = e->s;
        }
    }
    taskEXIT_CRITICAL(&sitzung_sperre);
    int r = __real_esp_tls_conn_new_sync(host, hostlen, port, &c, tls);
    if (e != NULL) {
        taskENTER_CRITICAL(&sitzung_sperre);
        e->benutzt--;
        taskEXIT_CRITICAL(&sitzung_sperre);
    }
    if (r == 1) {
        esp_tls_client_session_t *neu = esp_tls_get_client_session(tls);
        if (neu != NULL) {
            sitzung_legen(wer, neu);
        }
    } else {
        sitzung_legen(wer, NULL);
    }
    return r;
}

// ---------------------------------------------------------------------------
// Rechnen für Zertifikate

int __real_mbedtls_mpi_mul_mpi(mbedtls_mpi *z, const mbedtls_mpi *x, const mbedtls_mpi *y);

// Kleine Zahlen (Kurven bis 521 Bit) rechnet die CPU: Der RSA-Baustein
// braucht für Sperre, Takt und Speicher rund 30 µs, egal wie klein sie sind.
#define KLEIN 17
int __wrap_mbedtls_mpi_mul_mpi(mbedtls_mpi *z, const mbedtls_mpi *x, const mbedtls_mpi *y)
{
    size_t nx = (mbedtls_mpi_bitlen(x) + 31) / 32, ny = (mbedtls_mpi_bitlen(y) + 31) / 32;
    if (nx == 0 || ny == 0 || nx > KLEIN || ny > KLEIN) {
        return __real_mbedtls_mpi_mul_mpi(z, x, y);
    }
    uint32_t r[2 * KLEIN];
    const uint32_t *b = y->MBEDTLS_PRIVATE(p);
    memset(r, 0, ny * sizeof *r);
    for (size_t i = 0; i < nx; i++) {
        uint32_t a = x->MBEDTLS_PRIVATE(p)[i];
        uint64_t t = 0;
        for (size_t j = 0; j < ny; j++) {
            t += (uint64_t)a * b[j] + r[i + j];
            r[i + j] = (uint32_t)t;
            t >>= 32;
        }
        r[i + ny] = (uint32_t)t;
    }
    int s = x->MBEDTLS_PRIVATE(s) * y->MBEDTLS_PRIVATE(s);
    int f = mbedtls_mpi_grow(z, nx + ny);
    if (f != 0) {
        return f;
    }
    memcpy(z->MBEDTLS_PRIVATE(p), r, (nx + ny) * sizeof *r);
    memset(z->MBEDTLS_PRIVATE(p) + nx + ny, 0, (z->MBEDTLS_PRIVATE(n) - nx - ny) * sizeof *r);
    z->MBEDTLS_PRIVATE(s) = s;
    return 0;
}

int __real_mbedtls_ecp_muladd_restartable(mbedtls_ecp_group *grp, mbedtls_ecp_point *r, const mbedtls_mpi *m, const mbedtls_ecp_point *p,
                                          const mbedtls_mpi *n, const mbedtls_ecp_point *q, mbedtls_ecp_restart_ctx *rs);

static bool worte(const mbedtls_mpi *a, uint32_t w[12])
{
    return mbedtls_mpi_cmp_int(a, 0) >= 0 && mbedtls_mpi_write_binary_le(a, (unsigned char *)w, 48) == 0;
}

// Nur die Prüfung von Signaturen ruft das auf: alles öffentliche Werte.
int __wrap_mbedtls_ecp_muladd_restartable(mbedtls_ecp_group *grp, mbedtls_ecp_point *r, const mbedtls_mpi *m, const mbedtls_ecp_point *p,
                                          const mbedtls_mpi *n, const mbedtls_ecp_point *q, mbedtls_ecp_restart_ctx *rs)
{
    uint32_t w[6][12];
    if (grp->id == MBEDTLS_ECP_DP_SECP384R1 && p == &grp->G && mbedtls_ecp_check_pubkey(grp, q) == 0 && worte(m, w[0]) && worte(n, w[1]) &&
        worte(&q->MBEDTLS_PRIVATE(X), w[2]) && worte(&q->MBEDTLS_PRIVATE(Y), w[3])) {
        int e = esp32os_p384(w[4], w[5], w[0], w[1], w[2], w[3]);
        if (e == 0) {
            return mbedtls_ecp_set_zero(r);
        }
        if (e == 1) {
            int f = mbedtls_mpi_read_binary_le(&r->MBEDTLS_PRIVATE(X), (unsigned char *)w[4], 48);
            f = f != 0 ? f : mbedtls_mpi_read_binary_le(&r->MBEDTLS_PRIVATE(Y), (unsigned char *)w[5], 48);
            return f != 0 ? f : mbedtls_mpi_lset(&r->MBEDTLS_PRIVATE(Z), 1);
        }
    }
    return __real_mbedtls_ecp_muladd_restartable(grp, r, m, p, n, q, rs);
}
