// H5: Kacheln holen und bringen, ohne die CPU damit aufzuhalten.
//
// Der Treiber von ESP-IDF (dma2d_enqueue) richtet für jeden Auftrag einen
// Kanal neu ein und meldet sein Ende mit einer Unterbrechung: rund 25 µs je
// Auftrag, bei über 300 Aufträgen je Bild. Hier gehören uns die beiden
// Kanalpaare für die Dauer eines Bilds. Jeder ist ein Strang: eine Kette von
// Aufträgen, an die beide Kerne anhängen, während die DMA sie abarbeitet. Ob
// ein Auftrag fertig ist, steht in seinem Deskriptor.
#include <stdio.h>
#include <string.h>
#include "dma2d_priv.h"
#include "esp_attr.h"
#include "esp_cache.h"
#include "esp_cpu.h"
#include "esp_heap_caps.h"
#include "esp_private/dma2d.h"
#include "esp_rom_sys.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "hal/cache_ll.h"
#include "hal/dma2d_ll.h"
#include "soc/dma2d_channel.h"

// So viele Aufträge je Strang; unterwegs sind immer weniger (je Kachel zwei)
#define RING 32
// Einzelne Zeilen (`esp32os_strang_sammeln`): so viele auf einmal, und so
// viele solche Aufträge sind höchstens zugleich unterwegs
#define ZEILEN 64
#define LISTEN 8
typedef dma2d_descriptor_align8_t desk_t;

typedef struct {
    desk_t *t, *r;   // senden, empfangen: Adressen für die DMA …
    desk_t *tn, *rn; // … und dieselben am Cache vorbei
    uint32_t n;      // Aufträge seit Beginn des Bilds
    volatile int kanal; // −1: gehört uns nicht
    volatile bool gewollt, bestellt;
    portMUX_TYPE spin;
    dma2d_trans_config_t conf;
    dma2d_trans_t *trans;
} strang_t;

static strang_t S[2];
static dma2d_pool_handle_t pool;
static dma2d_dev_t *dev;
static desk_t *zeilen, *zeilen_n; // LISTEN × ZEILEN, wie `t` und `tn`
static uint8_t zuletzt[LISTEN];   // so viele Zeilen hatte ihr letzter Auftrag
int esp32os_strang_ende = 1; // Versuch: jeder Auftrag mit EOF

static void frei(strang_t *s)
{
    bool w = false;
    dma2d_force_end(s->trans, &w);
    // (erst jetzt: `trans` gehört bis hier dem Treiber)
    s->bestellt = false;
}

static bool IRAM_ATTR dran(uint32_t n, const dma2d_trans_channel_info_t *k, void *u)
{
    strang_t *s = u;
    int id = -1;
    for (uint32_t i = 0; i < n; i++) {
        dma2d_trigger_t a = { .periph = DMA2D_TRIG_PERIPH_M2M, .periph_sel_id = k[i].dir == DMA2D_CHANNEL_DIRECTION_TX ? SOC_DMA2D_TRIG_PERIPH_M2M_TX : SOC_DMA2D_TRIG_PERIPH_M2M_RX };
        dma2d_connect(k[i].chan, &a);
        id = k[i].chan->channel_id;
    }
    // (Der andere Kern kann gerade `beenden`: Nur einer von beiden gibt frei,
    // ein zweites Mal nähme den Kanal dem Nächsten weg)
    portENTER_CRITICAL_SAFE(&s->spin);
    const bool behalten = s->gewollt;
    s->n = 0;
    if (behalten) s->kanal = id;
    portEXIT_CRITICAL_SAFE(&s->spin);
    // zu spät gekommen (die Kanäle gehörten gerade dem JPEG-Baustein): zurück
    if (!behalten) frei(s);
    return false;
}

int esp32os_strang_start(void)
{
    if (pool) return 0;
    for (int i = 0; i < 2; i++) {
        strang_t *s = &S[i];
        const size_t b = RING * sizeof(desk_t);
        s->t = heap_caps_aligned_calloc(128, 1, b, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
        s->r = heap_caps_aligned_calloc(128, 1, b, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
        s->trans = heap_caps_calloc(1, dma2d_get_trans_elm_size(), MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT);
        if (!s->t || !s->r || !s->trans) return ESP_ERR_NO_MEM;
        // (nie wieder über den Cache: nichts davon darf darin liegen)
        esp_cache_msync(s->t, b, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
        esp_cache_msync(s->r, b, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
        s->tn = (desk_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(s->t);
        s->rn = (desk_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(s->r);
        s->kanal = -1;
        s->spin = (portMUX_TYPE)portMUX_INITIALIZER_UNLOCKED;
        s->conf = (dma2d_trans_config_t){ .tx_channel_num = 1, .rx_channel_num = 1, .channel_flags = DMA2D_CHANNEL_FUNCTION_FLAG_SIBLING, .on_job_picked = dran, .user_config = s };
    }
    const size_t lb = LISTEN * ZEILEN * sizeof(desk_t);
    zeilen = heap_caps_aligned_calloc(128, 1, lb, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
    if (!zeilen) return ESP_ERR_NO_MEM;
    // (die Reihenfolge in einer Liste ist immer dieselbe)
    for (int i = 0; i < LISTEN * ZEILEN - 1; i++) zeilen[i].next = &zeilen[i + 1];
    esp_cache_msync(zeilen, lb, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
    zeilen_n = (desk_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(zeilen);
    dma2d_pool_config_t c = {};
    esp_err_t e = dma2d_acquire_pool(&c, &pool);
    if (e == ESP_OK) dev = pool->hal.dev;
    return e;
}

void esp32os_strang_beenden(void);

// Vor einem Bild: beide Kanalpaare holen. Eines genügt; hat ein anderer
// Baustein eines davon, läuft alles über das andere.
bool esp32os_strang_beginnen(void)
{
    const int64_t bis = esp_timer_get_time() + 200000;
    for (;;) {
        for (int i = 0; i < 2; i++) {
            strang_t *s = &S[i];
            s->gewollt = true;
            // (in jeder Runde: Eine verspätete Bestellung kann gerade erst
            // zurückgehen)
            if (!s->bestellt) {
                s->bestellt = true;
                if (dma2d_enqueue(pool, &s->conf, s->trans) != ESP_OK) s->bestellt = false;
            }
        }
        if (S[0].kanal >= 0 || S[1].kanal >= 0) return true;
        if (esp_timer_get_time() > bis) break;
        vTaskDelay(1);
    }
    // Das Bild geht jetzt über den Treiber: Kämen die Bestellungen noch an,
    // hielten sie ihm die Kanäle ungenutzt fest
    esp32os_strang_beenden();
    return false;
}

// Nach einem Bild: alles fertig (`esp32os_strang_warten`), Kanäle zurück.
void esp32os_strang_beenden(void)
{
    for (int i = 0; i < 2; i++) {
        strang_t *s = &S[i];
        portENTER_CRITICAL(&s->spin);
        s->gewollt = false;
        const bool da = s->kanal >= 0;
        s->kanal = -1;
        portEXIT_CRITICAL(&s->spin);
        if (da) frei(s);
    }
}

// Entsteht gerade kein Bild?
bool esp32os_strang_ruht(void)
{
    return !S[0].gewollt && !S[1].gewollt;
}

static inline void IRAM_ATTR beschreiben_n(desk_t *d, const void *bild, int bb, int bh, int x, int y, int b, int h, bool ende, int worte)
{
    desk_t v = { 0 };
    v.vb_size = h;
    v.hb_length = b;
    v.dma2d_en = 1;
    v.suc_eof = ende;
    v.owner = DMA2D_DESCRIPTOR_BUFFER_OWNER_DMA;
    v.va_size = bh;
    v.ha_length = bb;
    v.pbyte = DMA2D_DESCRIPTOR_PBYTE_2B0_PER_PIXEL;
    v.y = y;
    v.x = x;
    v.mode = DMA2D_DESCRIPTOR_BLOCK_RW_MODE_SINGLE;
    v.buffer = (void *)bild;
    // (Wort für Wort, das Gerät liest erst nach dem Anhängen)
    // (memcpy: v über einen fremden Zeiger zu lesen, dürfte der Compiler
    // vor das Beschreiben ziehen)
    uint32_t a[5];
    memcpy(a, &v, sizeof a);
    volatile uint32_t *z = (volatile uint32_t *)d;
    for (int i = 0; i < worte; i++) z[i] = a[i];
}

static inline void IRAM_ATTR beschreiben(desk_t *d, const void *bild, int bb, int bh, int x, int y, int b, int h, bool ende)
{
    beschreiben_n(d, bild, bb, bh, x, y, b, h, ende, 5);
}

// Auftrag `n` von Strang s anhängen (seine Deskriptoren stehen da); das
// Senden beginnt mit `erster` und hört mit tn[n % RING] auf.
static inline void IRAM_ATTR anhaengen(strang_t *s, uint32_t n, desk_t *erster)
{
    const uint32_t k = n % RING;
    const int c = s->kanal;
    if (n == 0) {
        dma2d_ll_tx_set_desc_addr(dev, c, (uint32_t)erster);
        dma2d_ll_rx_set_desc_addr(dev, c, (uint32_t)&s->r[k]);
        __asm__ volatile("fence");
        dma2d_ll_rx_start(dev, c);
        dma2d_ll_tx_start(dev, c);
    } else {
        const uint32_t v = (n - 1) % RING;
        // erst empfangen, dann senden: Nie kommt etwas ohne Ziel
        *(volatile uint32_t *)&s->rn[v].next = (uint32_t)&s->r[k];
        *(volatile uint32_t *)&s->tn[v].next = (uint32_t)erster;
        __asm__ volatile("fence");
        dma2d_ll_rx_restart(dev, c);
        dma2d_ll_tx_restart(dev, c);
    }
}

// Rechteck b × h (RGB565) von (qx, qy) im Bild q (qb × qh) nach (zx, zy) im
// Bild z (zb × zh) kopieren lassen, über Strang `art` (0 oder 1). Liefert die
// Marke zum Warten.
volatile uint32_t *IRAM_ATTR esp32os_strang_senden(int art, const uint16_t *q, int qb, int qh, int qx, int qy, uint16_t *z, int zb, int zh, int zx, int zy, int b, int h)
{
    strang_t *s = &S[S[art].kanal >= 0 ? art : 1 - art];
    portENTER_CRITICAL(&s->spin);
    const uint32_t n = s->n++, k = n % RING;
    beschreiben(&s->tn[k], q, qb, qh, qx, qy, b, h, esp32os_strang_ende);
    beschreiben(&s->rn[k], z, zb, zh, zx, zy, b, h, esp32os_strang_ende);
    anhaengen(s, n, &s->t[k]);
    portEXIT_CRITICAL(&s->spin);
    return (volatile uint32_t *)&s->rn[k];
}

// Aus dem Bild q nur `h` Zeilen zu `b` Punkten ab Spalte qx holen, dicht
// untereinander ab der Ecke von z: Die i-te steht in der Zeile
// qy + ((erste + i) * schritt + schritt / 2) / 65536. Eine verkleinerte Karte
// braucht nicht mehr. Je Zeile ein Deskriptor zum Senden, einer für alles zum
// Empfangen. Unter `platz` (< LISTEN) ist höchstens ein Auftrag unterwegs.
volatile uint32_t *IRAM_ATTR esp32os_strang_sammeln(int art, int platz, const uint16_t *q, int qb, int qh, int qx, int qy, int erste, int schritt, uint16_t *z, int zb, int zh, int b, int h)
{
    desk_t *liste = zeilen + platz * ZEILEN, *ln = zeilen_n + platz * ZEILEN;
    int v = erste * schritt + schritt / 2;
    // (dort verliess der letzte Auftrag die Liste)
    if (zuletzt[platz] > 1) *(volatile uint32_t *)&ln[zuletzt[platz] - 2].next = (uint32_t)&liste[zuletzt[platz] - 1];
    zuletzt[platz] = h;
    for (int i = 0; i < h - 1; i++, v += schritt) beschreiben_n(&ln[i], q, qb, qh, qx, qy + (v >> 16), b, 1, false, 4);
    strang_t *s = &S[S[art].kanal >= 0 ? art : 1 - art];
    portENTER_CRITICAL(&s->spin);
    const uint32_t n = s->n++, k = n % RING;
    beschreiben(&s->tn[k], q, qb, qh, qx, qy + (v >> 16), b, 1, esp32os_strang_ende);
    beschreiben(&s->rn[k], z, zb, zh, 0, 0, b, h, esp32os_strang_ende);
    if (h > 1) *(volatile uint32_t *)&ln[h - 2].next = (uint32_t)&s->t[k];
    anhaengen(s, n, h > 1 ? liste : &s->t[k]);
    portEXIT_CRITICAL(&s->spin);
    return (volatile uint32_t *)&s->rn[k];
}

// Wartet auf den Auftrag mit dieser Marke; false nach 200 ms.
// `wach`: Ein Bild entsteht, der Kern bleibt so lange (höchstens 5 ms) bei der
// Anzeige. Schliefe sie, füllten Programme in der Zeit den Speicherbus (ein
// neuer Glasgrund rechnet auf beiden Kernen), und aus 0,2 ms Warten wurden
// 4 bis 7.
bool IRAM_ATTR esp32os_strang_warten(volatile uint32_t *marke, bool wach)
{
    if (!marke) return true;
    // (Wort 0, Bit 31: Der Deskriptor gehört noch der DMA)
    const uint32_t ab = esp_cpu_get_cycle_count(), geduld = (wach ? 5000 : 100) * esp_rom_get_cpu_ticks_per_us();
    while (*marke >> 31) {
        if (esp_cpu_get_cycle_count() - ab < geduld) continue;
        const int64_t bis = esp_timer_get_time() + 200000;
        while (*marke >> 31) {
            if (esp_timer_get_time() > bis) return false;
            vTaskDelay(1);
        }
    }
    return true;
}

// Der Cache vergisst ganze Zeilen (`raus`: schreibt sie zurück). Nur interner
// RAM, kurz und ohne die Sperre von ESP-IDF, an der ein Kern sonst einschläft.
void IRAM_ATTR esp32os_cache_intern(void *p, size_t n, bool raus)
{
    const UBaseType_t m = portSET_INTERRUPT_MASK_FROM_ISR();
    esp_cache_msync(p, n, raus ? ESP_CACHE_MSYNC_FLAG_DIR_C2M : ESP_CACHE_MSYNC_FLAG_DIR_M2C);
    portCLEAR_INTERRUPT_MASK_FROM_ISR(m);
}

// Versuch: Wie hängt man Aufträge an, und woran ist zu erkennen, dass einer
// fertig ist? Drei Aufträge; je Auftrag die Zeit (Takte), bis der Deskriptor
// frei wird, bis das Register ihn als beendet nennt, bis der letzte Punkt da
// ist. `art`: 0 ein Auftrag, 1 ebenso über den Cache geschrieben, 2 Kette
// vorher verbunden, 3 im Leerlauf anhängen (restart), 4 im Leerlauf neu
// beginnen, 5 laufend anhängen (restart), 6 laufend nur verbinden, 7 wie 5
// ohne EOF, 8 wie 2 ohne EOF, 9 wie 5, aber erst, wenn der erste läuft
void esp32os_strang_sonde(const uint16_t *q, int qb, int qh, uint16_t *z, int art, char *text, size_t n)
{
    char *e = text + n;
    for (int k = 0; k < 3 * 8192; k++) z[k] = 0x1234;
    esp_cache_msync(z, 3 * 16384, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
    if (!esp32os_strang_beginnen()) return;
    strang_t *s = &S[S[0].kanal >= 0 ? 0 : 1];
    const int c = s->kanal, anzahl = art < 2 ? 1 : 3;
    const bool ende = art != 7 && art != 8;
    volatile uint16_t *zn = (volatile uint16_t *)CACHE_LL_L2MEM_NON_CACHE_ADDR(z);
    uint32_t t[3][3] = { 0 }, wort[3] = { 0 }, tt, roh = 0, troh = 0;
    for (int i = 0; i < anzahl; i++) {
        beschreiben(art == 1 ? &s->t[i] : &s->tn[i], q, qb, qh, 64 * i, 0, 64, 128, ende);
        beschreiben(art == 1 ? &s->r[i] : &s->rn[i], z + i * 8192, 64, 128, 0, 0, 64, 128, ende);
        if ((art == 2 || art == 8) && i) {
            *(volatile uint32_t *)&s->rn[i - 1].next = (uint32_t)&s->r[i];
            *(volatile uint32_t *)&s->tn[i - 1].next = (uint32_t)&s->t[i];
        }
    }
    if (art == 1) {
        esp_cache_msync(s->t, 128, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
        esp_cache_msync(s->r, 128, ESP_CACHE_MSYNC_FLAG_DIR_C2M | ESP_CACHE_MSYNC_FLAG_INVALIDATE);
    }
    __asm__ volatile("fence");
    dma2d_ll_rx_clear_interrupt_status(dev, c, UINT32_MAX);
    dma2d_ll_tx_clear_interrupt_status(dev, c, UINT32_MAX);
    const uint32_t t0 = esp_cpu_get_cycle_count();
    dma2d_ll_tx_set_desc_addr(dev, c, (uint32_t)&s->t[0]);
    dma2d_ll_rx_set_desc_addr(dev, c, (uint32_t)&s->r[0]);
    dma2d_ll_tx_start(dev, c);
    dma2d_ll_rx_start(dev, c);
    int naechster = art == 2 || art == 8 ? 3 : 1;
    do {
        tt = esp_cpu_get_cycle_count() - t0;
        const uint32_t adr = dev->in_channel[c].in_suc_eof_des_addr.val, r = dev->in_channel[c].in_int_raw.val;
        if (!roh && (r & ~3)) { roh = r; troh = tt; }
        for (int i = 0; i < anzahl; i++) {
            if (!t[i][0] && !(*(volatile uint32_t *)&s->rn[i] >> 31)) { t[i][0] = tt; wort[i] = *(volatile uint32_t *)&s->rn[i]; }
            if (!t[i][1] && adr == (uint32_t)&s->r[i]) t[i][1] = tt;
            if (!t[i][2] && zn[i * 8192 + 8191] != 0x1234) t[i][2] = tt;
        }
        if (naechster < anzahl) {
            const bool leer = art == 3 || art == 4;
            if (leer ? t[naechster - 1][2] && tt - t[naechster - 1][2] > 3600 : art != 9 || tt > 3000 * naechster) {
                const int i = naechster++;
                if (art != 4) {
                    *(volatile uint32_t *)&s->rn[i - 1].next = (uint32_t)&s->r[i];
                    *(volatile uint32_t *)&s->tn[i - 1].next = (uint32_t)&s->t[i];
                    __asm__ volatile("fence");
                    if (art != 6) { dma2d_ll_rx_restart(dev, c); dma2d_ll_tx_restart(dev, c); }
                } else {
                    dma2d_ll_tx_set_desc_addr(dev, c, (uint32_t)&s->t[i]);
                    dma2d_ll_rx_set_desc_addr(dev, c, (uint32_t)&s->r[i]);
                    dma2d_ll_tx_start(dev, c);
                    dma2d_ll_rx_start(dev, c);
                }
            }
        }
    } while (tt < 500000);
    int falsch = 0;
    for (int i = 0; i < anzahl; i++) for (int y = 0; y < 128; y++) for (int x = 0; x < 64; x++) falsch += zn[i * 8192 + y * 64 + x] != q[y * qb + 64 * i + x];
    text += snprintf(text, e - text, "Art %d Kanal %d, Fehler %08lx nach %lu, %d Punkte falsch;", art, c, roh, troh, falsch);
    for (int i = 0; i < anzahl; i++) text += snprintf(text, e - text, " [%lu %lu %lu, %08lx]", t[i][0], t[i][1], t[i][2], wort[i]);
    snprintf(text, e - text, " rx %08lx/%08lx tx %08lx/%08lx", dev->in_channel[c].in_int_raw.val, dev->in_channel[c].in_state.val, dev->out_channel[c].out_int_raw.val, dev->out_channel[c].out_state.val);
    esp32os_strang_beenden();
}

void esp32os_strang_zustand(char *t, size_t n)
{
    char *e = t + n;
    for (int i = 0; i < 2; i++) {
        const int c = S[i].kanal;
        if (c < 0) continue;
        t += snprintf(t, e - t, "Strang %d Kanal %d: n %lu, rx roh %08lx Zustand %08lx, tx roh %08lx Zustand %08lx; ", i, c, S[i].n,
            dev->in_channel[c].in_int_raw.val, dev->in_channel[c].in_state.val, dev->out_channel[c].out_int_raw.val, dev->out_channel[c].out_state.val);
    }
}
