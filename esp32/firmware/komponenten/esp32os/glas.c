// H6: Glas mit den Vektorbefehlen des ESP32-P4 (PIE), siehe `Vektor` in
// kern/src/glas.rs. Beide Schleifen rechnen Bit für Bit dasselbe wie die
// Fassung dort; `glas_pruefen` in der Firmware vergleicht sie beim Start.
//
// ESP-IDF 5.5.5 sichert die Vektorregister beim Wechsel der Aufgabe nur zum
// Teil: q3 fehlt (portasm.S, pie_save_regs), und SAR kommt mit FFT_BIT_WIDTH
// vertauscht zurück (pie_restore_regs). Darum laufen hier kurze Stücke ohne
// Unterbrechung (höchstens rund 10 µs), jedes setzt SAR selbst, und q3 bleibt
// frei – die Anzeige benutzt es beim Drehen der Kacheln.
//
// Die Vektorbefehle kennen nur a0–a5 und wenige andere Register. Festgelegt
// werden sie erst, wenn die Unterbrechungen gesperrt sind: Das ist ein
// Funktionsaufruf, und der darf sie überschreiben.
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include "freertos/FreeRTOS.h"

// z = a + (b - a) * f / 16 für `n` Achtergruppen
void esp32os_glas_mitte(int16_t *z_, const int16_t *a_, const int16_t *b_, int n_, int f)
{
    int16_t faktor = (int16_t)f;
    if (n_ <= 0) return;
    UBaseType_t frei = portSET_INTERRUPT_MASK_FROM_ISR();
    register int16_t *z asm("a0") = z_;
    register const int16_t *a asm("a1") = a_;
    register const int16_t *b asm("a2") = b_;
    register const int16_t *pf asm("a3") = &faktor;
    register int vier asm("a4") = 4;
    register int n asm("a5") = n_;
    asm volatile(
        "esp.movx.w.sar %[vier]\n"
        "esp.vldbc.16.ip q7, %[pf], 0\n"
        "1:\n"
        "esp.vld.128.ip q0, %[a], 16\n"
        "esp.vld.128.ip q1, %[b], 16\n"
        "esp.vsub.s16 q1, q1, q0\n"
        "esp.vmul.s16 q1, q1, q7\n"
        "esp.vadd.s16 q0, q0, q1\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[n], %[n], -1\n"
        "bnez %[n], 1b\n"
        : [z] "+r"(z), [a] "+r"(a), [b] "+r"(b), [pf] "+r"(pf), [n] "+r"(n)
        : [vier] "r"(vier)
        : "memory");
    portCLEAR_INTERRUPT_MASK_FROM_ISR(frei);
}

// Eine Farbe: Anfang und Schritt der Gruppe für alle acht Punkte, dazu die
// Schwellen; danach die Maske in q2
#define FARBE(q) \
    "esp.vldbc.16.ip " q ", %[k], 2\n" \
    "esp.vldbc.16.ip q1, %[k], 2\n" \
    "esp.vmul.s16 q1, q1, q7\n" \
    "esp.vld.128.ip q2, %[t], 16\n" \
    "esp.vadd.s16 " q ", " q ", q1\n" \
    "esp.vadd.s16 " q ", " q ", q2\n" \
    "esp.vld.128.ip q2, %[t], 16\n"

// `n` Gruppen ab `k` (je 6 Zahlen) zu Punkten; `ENDE` legt 8 oder 4 davon ab
#define PUNKTE(ENDE) \
    asm volatile( \
        "esp.movx.w.sar %[vier]\n" \
        "esp.vld.128.ip q7, %[u], 16\n" \
        "esp.vld.128.ip q6, %[u], 16\n" \
        "1:\n" \
        FARBE("q0") \
        "esp.vadd.u16 q0, q0, q0\n" \
        "esp.andq q0, q0, q2\n" \
        FARBE("q4") \
        "esp.andq q4, q4, q2\n" \
        FARBE("q5") \
        "esp.vmul.u16 q5, q5, q6\n" \
        "esp.andq q5, q5, q2\n" \
        "esp.orq q4, q4, q5\n" \
        "esp.vmul.u16 q4, q4, q6\n" \
        "esp.orq q0, q0, q4\n" \
        ENDE \
        "addi %[t], %[t], -96\n" \
        "addi %[n], %[n], -1\n" \
        "bnez %[n], 1b\n" \
        : [z] "+r"(z), [k] "+r"(k), [t] "+r"(t), [u] "+r"(u), [n] "+r"(n) \
        : [vier] "r"(vier) \
        : "memory")

void esp32os_glas_punkte(uint16_t *z_, const int16_t *k_, const int16_t *tafel, int gruppen, bool acht)
{
    while (gruppen > 0) {
        int teil = gruppen < 64 ? gruppen : 64;
        gruppen -= teil;
        UBaseType_t frei = portSET_INTERRUPT_MASK_FROM_ISR();
        register uint16_t *z asm("a0") = z_;
        register const int16_t *k asm("a1") = k_;
        register const int16_t *t asm("a2") = tafel;
        register const int16_t *u asm("a3") = tafel + 48;
        register int vier asm("a4") = 4;
        register int n asm("a5") = teil;
        if (acht) PUNKTE("esp.vst.128.ip q0, %[z], 16\n");
        else PUNKTE("esp.vst.l.64.ip q0, %[z], 8\n");
        z_ = z;
        k_ = k;
        portCLEAR_INTERRUPT_MASK_FROM_ISR(frei);
    }
}

// Schatten: je Punkt bleiben `m`/32 (0 bis 32) von jedem Farbanteil. Rot und
// Grün rechnen an ihrer Stelle im Wort, die Maske nimmt den Bruch weg.
void esp32os_abdunkeln(uint16_t *p_, const int16_t *m_, int gruppen)
{
    static const uint16_t masken[3] = {0xF800, 0x07E0, 0x001F};
    while (gruppen > 0) {
        int teil = gruppen < 64 ? gruppen : 64;
        gruppen -= teil;
        UBaseType_t frei = portSET_INTERRUPT_MASK_FROM_ISR();
        register uint16_t *z asm("a0") = p_;
        register const int16_t *m asm("a1") = m_;
        register const uint16_t *k asm("a2") = masken;
        register int fuenf asm("a4") = 5;
        register int n asm("a5") = teil;
        asm volatile(
            "esp.movx.w.sar %[fuenf]\n"
            "esp.vldbc.16.ip q5, %[k], 2\n"
            "esp.vldbc.16.ip q6, %[k], 2\n"
            "esp.vldbc.16.ip q7, %[k], -4\n"
            "1:\n"
            "esp.vld.128.ip q0, %[z], 0\n"
            "esp.vld.128.ip q1, %[m], 16\n"
            "esp.andq q2, q0, q5\n"
            "esp.andq q4, q0, q6\n"
            "esp.andq q0, q0, q7\n"
            "esp.vmul.u16 q2, q2, q1\n"
            "esp.vmul.u16 q4, q4, q1\n"
            "esp.vmul.u16 q0, q0, q1\n"
            "esp.andq q2, q2, q5\n"
            "esp.andq q4, q4, q6\n"
            "esp.orq q0, q0, q2\n"
            "esp.orq q0, q0, q4\n"
            "esp.vst.128.ip q0, %[z], 16\n"
            "addi %[n], %[n], -1\n"
            "bnez %[n], 1b\n"
            : [z] "+r"(z), [m] "+r"(m), [k] "+r"(k), [n] "+r"(n)
            : [fuenf] "r"(fuenf)
            : "memory");
        p_ = z;
        m_ = m;
        portCLEAR_INTERRUPT_MASK_FROM_ISR(frei);
    }
}

// Dasselbe für ein Feld: `zeilen` Zeilen, jede `breit` Gruppen nach der
// vorigen, `gruppen` lang. `spalten`: `m` nennt vier Zeilen Gruppe für Gruppe,
// dann von vorn; sonst je Zeile eine Gruppe, die in ihr überall gilt.
void esp32os_abdunkeln_feld(uint16_t *p, int breit, int gruppen, int zeilen, const int16_t *m, bool spalten)
{
    static const uint16_t masken[3] = {0xF800, 0x07E0, 0x001F};
    // höchstens rund 64 Gruppen lang ohne Unterbrechungen
    int hoch = gruppen < 64 ? 64 / gruppen : 1;
    int i = 0;
    while (i < zeilen) {
        int bis = i + hoch < zeilen ? i + hoch : zeilen;
        UBaseType_t frei = portSET_INTERRUPT_MASK_FROM_ISR();
        register const uint16_t *k asm("a2") = masken;
        register int fuenf asm("a4") = 5;
        asm volatile(
            "esp.movx.w.sar %[fuenf]\n"
            "esp.vldbc.16.ip q5, %[k], 2\n"
            "esp.vldbc.16.ip q6, %[k], 2\n"
            "esp.vldbc.16.ip q7, %[k], -4\n"
            : [k] "+r"(k)
            : [fuenf] "r"(fuenf)
            : "memory");
        for (; i < bis; i++) {
            register uint16_t *z asm("a0") = p + (size_t)i * breit * 8;
            register const int16_t *w asm("a1") = m + (spalten ? (i & 3) * gruppen : i) * 8;
            register int n asm("a5") = gruppen;
            register int weiter asm("a3") = spalten ? 16 : 0;
            asm volatile(
                "1:\n"
                "esp.vld.128.ip q0, %[z], 0\n"
                "esp.vld.128.ip q1, %[w], 0\n"
                "add %[w], %[w], %[s]\n"
                "esp.andq q2, q0, q5\n"
                "esp.andq q4, q0, q6\n"
                "esp.andq q0, q0, q7\n"
                "esp.vmul.u16 q2, q2, q1\n"
                "esp.vmul.u16 q4, q4, q1\n"
                "esp.vmul.u16 q0, q0, q1\n"
                "esp.andq q2, q2, q5\n"
                "esp.andq q4, q4, q6\n"
                "esp.orq q0, q0, q2\n"
                "esp.orq q0, q0, q4\n"
                "esp.vst.128.ip q0, %[z], 16\n"
                "addi %[n], %[n], -1\n"
                "bnez %[n], 1b\n"
                : [z] "+r"(z), [w] "+r"(w), [n] "+r"(n)
                : [s] "r"(weiter)
                : "memory");
        }
        portCLEAR_INTERRUPT_MASK_FROM_ISR(frei);
    }
}

// Die beiden folgenden gehen ein Feld durch: `zeilen` Zeilen zu `gruppen`
// Achtergruppen, jede `breit` Gruppen nach der vorigen, in beiden Bildern
// gleich. Höchstens 64 Gruppen am Stück ohne Unterbrechungen.
#define FELD(ANFANG, ZEILE) \
    for (int ab = 0; ab < gruppen; ab += 64) { \
        int teil = gruppen - ab < 64 ? gruppen - ab : 64; \
        int hoch = 64 / teil; \
        for (int i = 0; i < zeilen;) { \
            int bis = i + hoch < zeilen ? i + hoch : zeilen; \
            UBaseType_t frei_ = portSET_INTERRUPT_MASK_FROM_ISR(); \
            ANFANG; \
            for (; i < bis; i++) { \
                register uint16_t *z asm("a0") = z_ + ((size_t)i * breit + ab) * 8; \
                register const uint16_t *o asm("a1") = o_ + ((size_t)i * breit + ab) * 8; \
                register int n asm("a5") = teil; \
                ZEILE; \
            } \
            portCLEAR_INTERRUPT_MASK_FROM_ISR(frei_); \
        } \
    }

// Rollender Inhalt über seinen Grund: Wo `o` die Farbe `frei` hat, bleibt `z`.
void esp32os_ueberlegen(uint16_t *z_, const uint16_t *o_, int breit, int gruppen, int zeilen, uint16_t frei)
{
    FELD({
        register const uint16_t *k asm("a2") = &frei;
        asm volatile("esp.vldbc.16.ip q7, %[k], 0\n" : [k] "+r"(k) : : "memory");
    }, {
        asm volatile(
            "1:\n"
            "esp.vld.128.ip q0, %[z], 0\n"
            "esp.vld.128.ip q1, %[o], 16\n"
            "esp.vcmp.eq.s16 q4, q1, q7\n"
            "esp.xorq q0, q0, q1\n"
            "esp.andq q0, q0, q4\n"
            "esp.xorq q0, q0, q1\n"
            "esp.vst.128.ip q0, %[z], 16\n"
            "addi %[n], %[n], -1\n"
            "bnez %[n], 1b\n"
            : [z] "+r"(z), [o] "+r"(o), [n] "+r"(n)
            :
            : "memory");
    })
}

// Übergänge in Achteln aus Mittelwerten, wie `achtel` in kern/src/grafik.rs:
// q0 = unten, q1 = oben, q2 = Zwischenstand, q7 = Maske 0xF7DE; SAR = 1
#define AB(q) \
    "esp.xorq q4, q2, " q "\n" \
    "esp.andq q4, q4, q7\n" \
    "esp.vsr.u32 q4, q4\n" \
    "esp.andq q2, q2, " q "\n" \
    "esp.vadd.u16 q2, q2, q4\n"
#define AUF(q) \
    "esp.xorq q4, q2, " q "\n" \
    "esp.andq q4, q4, q7\n" \
    "esp.vsr.u32 q4, q4\n" \
    "esp.orq q2, q2, " q "\n" \
    "esp.vsub.u16 q2, q2, q4\n"
#define MISCHEN(DANN) \
    asm volatile( \
        "1:\n" \
        "esp.vld.128.ip q0, %[z], 0\n" \
        "esp.vld.128.ip q1, %[o], 16\n" \
        "esp.xorq q4, q0, q1\n" \
        "esp.andq q4, q4, q7\n" \
        "esp.vsr.u32 q4, q4\n" \
        "esp.andq q2, q0, q1\n" \
        "esp.vadd.u16 q2, q2, q4\n" \
        DANN \
        "esp.vst.128.ip q2, %[z], 16\n" \
        "addi %[n], %[n], -1\n" \
        "bnez %[n], 1b\n" \
        : [z] "+r"(z), [o] "+r"(o), [n] "+r"(n) \
        : \
        : "memory")

void esp32os_mischen(uint16_t *z_, const uint16_t *o_, int breit, int gruppen, int zeilen, int achtel)
{
    static const uint16_t maske = 0xF7DE;
    FELD({
        register const uint16_t *k asm("a2") = &maske;
        register int eins asm("a4") = 1;
        asm volatile("esp.movx.w.sar %[eins]\nesp.vldbc.16.ip q7, %[k], 0\n" : [k] "+r"(k) : [eins] "r"(eins) : "memory");
    }, {
        switch (achtel) {
        case 1: MISCHEN(AUF("q0") AB("q0")); break;
        case 2: MISCHEN(AUF("q0")); break;
        case 3: MISCHEN(AUF("q1") AB("q0")); break;
        case 4: MISCHEN(""); break;
        case 5: MISCHEN(AUF("q0") AB("q1")); break;
        case 6: MISCHEN(AUF("q1")); break;
        default: MISCHEN(AUF("q1") AB("q1")); break;
        }
    })
}

// `o` über `z`, wo in `m` eine Eins steht: je Gruppe ein Byte, das unterste
// Bit für den ersten Punkt. (Ohne q3: Beim Wechsel der Aufgabe ginge es
// verloren, siehe oben.)
void esp32os_maskiert(uint16_t *z_, const uint16_t *o_, const uint8_t *m_, int gruppen)
{
    static const uint16_t bits[8] __attribute__((aligned(16))) = {1, 2, 4, 8, 16, 32, 64, 128};
    register uint16_t *z asm("a0") = z_;
    register const uint16_t *o asm("a1") = o_;
    register const uint8_t *m asm("a2") = m_;
    register const uint16_t *b asm("a3") = bits;
    register int n asm("a5") = gruppen;
    if (n <= 0) return;
    asm volatile(
        "esp.vld.128.ip q6, %[b], 0\n"
        "1:\n"
        "esp.vldbc.8.ip q4, %[m], 1\n"
        "esp.vld.128.ip q0, %[z], 0\n"
        "esp.vld.128.ip q1, %[o], 16\n"
        "esp.andq q4, q4, q6\n"
        "esp.vcmp.eq.s16 q4, q4, q6\n"
        "esp.xorq q1, q0, q1\n"
        "esp.andq q1, q1, q4\n"
        "esp.xorq q0, q0, q1\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[n], %[n], -1\n"
        "bnez %[n], 1b\n"
        : [z] "+r"(z), [o] "+r"(o), [m] "+r"(m), [b] "+r"(b), [n] "+r"(n)
        :
        : "memory");
}

// `a` von 32 Teilen `o` über die Punkte in `z`, je Punkt genau wie
// `mischen565`: je Farbanteil (z · (32 − a) + o · a) >> 5. Rot und Blau gehen
// zusammen, Grün für sich, jeder an seinem Platz: Der breite Zähler (QACC)
// fasst das Produkt, und was der Schieber darunter übrig lässt, fällt mit der
// Maske weg.
void esp32os_anteil(uint16_t *z_, const uint16_t *o_, int gruppen, int a)
{
    const uint16_t zahlen[4] = {0xF81F, 0x07E0, (uint16_t)(32 - a), (uint16_t)a};
    register uint16_t *z asm("a0") = z_;
    register const uint16_t *o asm("a1") = o_;
    register const uint16_t *k asm("a2") = zahlen;
    register int n asm("a3") = gruppen;
    register int fuenf asm("a4") = 5;
    if (n <= 0) return;
    asm volatile(
        "esp.vldbc.16.ip q4, %[k], 2\n"
        "esp.vldbc.16.ip q5, %[k], 2\n"
        "esp.vldbc.16.ip q6, %[k], 2\n"
        "esp.vldbc.16.ip q7, %[k], 0\n"
        "1:\n"
        "esp.vld.128.ip q0, %[z], 0\n"
        "esp.vld.128.ip q1, %[o], 16\n"
        "esp.zero.qacc\n"
        "esp.andq q2, q0, q4\n"
        "esp.vmulas.u16.qacc q2, q6\n"
        "esp.andq q2, q1, q4\n"
        "esp.vmulas.u16.qacc q2, q7\n"
        "esp.andq q0, q0, q5\n"
        "esp.andq q1, q1, q5\n"
        "esp.srcmb.u16.qacc q2, %[f], 0\n"
        "esp.zero.qacc\n"
        "esp.vmulas.u16.qacc q0, q6\n"
        "esp.vmulas.u16.qacc q1, q7\n"
        "esp.andq q2, q2, q4\n"
        "esp.srcmb.u16.qacc q0, %[f], 0\n"
        "esp.andq q0, q0, q5\n"
        "esp.orq q0, q0, q2\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[n], %[n], -1\n"
        "bnez %[n], 1b\n"
        : [z] "+r"(z), [o] "+r"(o), [n] "+r"(n), [k] "+r"(k) : [f] "r"(fuenf) : "memory");
}

// Spiele (game/src/vektor.rs): Zeilenstücke aus `gruppen` ausgerichteten
// Achtergruppen. Beide laufen ohne Sperre: Sie brauchen weder SAR noch q3, und
// alles andere sichert der Wechsel der Aufgabe.

// Alle Punkte auf `c`; 64 Byte (eine Zeile des Caches) je Durchgang.
void esp32os_fuellen(uint16_t *z_, int gruppen, uint16_t c)
{
    if (gruppen <= 0) return;
    register uint16_t *z asm("a0") = z_;
    register const uint16_t *k asm("a1") = &c;
    register int n asm("a2") = gruppen >> 2;
    register int rest asm("a3") = gruppen & 3;
    asm volatile(
        "esp.vldbc.16.ip q0, %[k], 0\n"
        "beqz %[n], 2f\n"
        "1:\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[n], %[n], -1\n"
        "bnez %[n], 1b\n"
        "2:\n"
        "beqz %[rest], 4f\n"
        "3:\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[rest], %[rest], -1\n"
        "bnez %[rest], 3b\n"
        "4:\n"
        : [z] "+r"(z), [k] "+r"(k), [n] "+r"(n), [rest] "+r"(rest)
        :
        : "memory");
}

// `t` von 32 Teilen der Farbe `c` über jeden Punkt, genau wie `mix` in
// game/src/gfx.rs: je Farbanteil (z · (32 − t) + c · t) >> 5. Gerechnet wie in
// `esp32os_anteil`; Grün ist, was ohne Rot und Blau übrig bleibt, so reichen
// zwei Register zum Rechnen.
void esp32os_faerben(uint16_t *z_, int gruppen, uint16_t c, int t)
{
    if (gruppen <= 0) return;
    const uint16_t zahlen[5] = {0xF81F, (uint16_t)(32 - t), (uint16_t)t, c & 0xF81F, c & 0x07E0};
    register uint16_t *z asm("a0") = z_;
    register const uint16_t *k asm("a1") = zahlen;
    register int n asm("a2") = gruppen;
    register int fuenf asm("a3") = 5;
    asm volatile(
        "esp.vldbc.16.ip q2, %[k], 2\n"
        "esp.vldbc.16.ip q4, %[k], 2\n"
        "esp.vldbc.16.ip q5, %[k], 2\n"
        "esp.vldbc.16.ip q6, %[k], 2\n"
        "esp.vldbc.16.ip q7, %[k], 0\n"
        "1:\n"
        "esp.vld.128.ip q0, %[z], 0\n"
        "esp.zero.qacc\n"
        "esp.andq q1, q0, q2\n"
        "esp.xorq q0, q0, q1\n"
        "esp.vmulas.u16.qacc q1, q4\n"
        "esp.vmulas.u16.qacc q6, q5\n"
        "esp.srcmb.u16.qacc q1, %[f], 0\n"
        "esp.zero.qacc\n"
        "esp.vmulas.u16.qacc q0, q4\n"
        "esp.vmulas.u16.qacc q7, q5\n"
        "esp.srcmb.u16.qacc q0, %[f], 0\n"
        // Rot und Blau aus q1, Grün aus q0
        "esp.xorq q1, q1, q0\n"
        "esp.andq q1, q1, q2\n"
        "esp.xorq q0, q0, q1\n"
        "esp.vst.128.ip q0, %[z], 16\n"
        "addi %[n], %[n], -1\n"
        "bnez %[n], 1b\n"
        : [z] "+r"(z), [k] "+r"(k), [n] "+r"(n)
        : [f] "r"(fuenf)
        : "memory");
}

// Dreiecke und Vierecke der Spiele (game/src/render.rs, `Prim`, gleicher Aufbau
// bis `farbe`).
struct kante { uint32_t x, d; };        // Spalte (16.16) und Schritt je Zeile
struct prim {
    int16_t oben, links_unten, rechts_unten, unten;
    struct kante links[2], rechts[2];
    uint32_t z, dzdx, dzdy;             // Tiefe (16.16) in Spalte 0 der Zeile `oben`
    uint16_t farbe;
};

// [k]: Punkte ab `k` einer Achtergruppe
#define AB(k) {-(0 >= k), -(1 >= k), -(2 >= k), -(3 >= k), -(4 >= k), -(5 >= k), -(6 >= k), -(7 >= k)}
static const int16_t punkte_ab[9][8] __attribute__((aligned(16))) = {
    AB(0), AB(1), AB(2), AB(3), AB(4), AB(5), AB(6), AB(7), AB(8)};
#undef AB

// Zeilen `y` bis vor `ende` ab `z` (Tiefe) und `c` (Farbe), jede von der linken
// bis vor die rechte Kante: Wo die neue Tiefe grösser ist als die alte, kommen
// sie und die Farbe hinein (`halb`: nur die Farbe, zur Hälfte). `gezeichnet`
// zählt Zeilenstücke und Punkte.
//
// Die Tiefen einer Achtergruppe stehen als 32-Bit-Zahlen in q0 und q1; ihre
// oberen Hälften trennt `vunzip` ab (nach q5). Punkte ausserhalb der Kanten
// bekommen Tiefe 0, die nie grösser ist. q2 (Schritt je Gruppe) und q7 (Farbe)
// gelten für alle Zeilen. Ohne Sperre wie oben (kein SAR, kein q3).
void esp32os_decken(uint16_t *z, uint16_t *c, const struct prim *p, int breite, int y, int ende, uint32_t *gezeichnet, bool halb)
{
    const uint32_t dz = p->dzdx;
    const uint32_t e[8] __attribute__((aligned(16))) = {0, dz, 2 * dz, 3 * dz, 4 * dz, 8 * dz, p->farbe, 0};
    const uint16_t misch[3] = {0xF7DE, 1, p->farbe & 0xF7DE};
    const struct kante *l = p->links, *r = p->rechts;
    int dl = y - p->oben, dr = dl;
    if (y >= p->links_unten) { l++; dl = y - p->links_unten; }
    if (y >= p->rechts_unten) { r++; dr = y - p->rechts_unten; }
    uint32_t xl = l->x + dl * l->d, xr = r->x + dr * r->d, zz = p->z + (y - p->oben) * p->dzdy;
    uint32_t stuecke = 0, punkte = 0;
    {
        register const uint32_t *k asm("a5") = e + 5;
        asm volatile("esp.vldbc.32.ip q2, %[k], 4\n"
                     "esp.vldbc.16.ip q7, %[k], 0\n" : [k] "+r"(k) : : "memory");
    }
#define TIEFEN \
        "esp.orq q4, q0, q0\n" \
        "esp.orq q5, q1, q1\n" \
        "esp.vunzip.16 q4, q5\n"
// (rückt q0 und q1 nebenbei weiter, wo sonst auf den Speicher gewartet würde)
#define DECKEN \
        "esp.vld.128.ip q4, %[z], 0\n" \
        "esp.vadd.s32 q0, q0, q2\n" \
        "esp.vcmp.gt.u16 q6, q5, q4\n" \
        "esp.vmax.u16 q4, q4, q5\n" \
        "esp.vst.128.ip q4, %[z], 16\n" \
        "esp.vld.128.ip q4, %[c], 0\n" \
        "esp.vadd.s32 q1, q1, q2\n" \
        "esp.xorq q5, q4, q7\n" \
        "esp.andq q5, q5, q6\n" \
        "esp.xorq q4, q4, q5\n" \
        "esp.vst.128.ip q4, %[c], 16\n"
#define MISCHEN \
        "esp.vld.128.ip q4, %[z], 16\n" \
        "esp.vadd.s32 q0, q0, q2\n" \
        "esp.vcmp.gt.u16 q6, q5, q4\n" \
        "esp.vldbc.16.ip q7, %[m], 2\n" \
        "esp.vld.128.ip q4, %[c], 0\n" \
        "esp.vadd.s32 q1, q1, q2\n" \
        "esp.andq q5, q4, q7\n" \
        "esp.vldbc.16.ip q7, %[m], 2\n" \
        "esp.zero.qacc\n" \
        "esp.vmulas.u16.qacc q5, q7\n" \
        "esp.vldbc.16.ip q5, %[m], -4\n" \
        "esp.vmulas.u16.qacc q5, q7\n" \
        "esp.srcmb.u16.qacc q5, %[eins], 0\n" \
        "esp.xorq q5, q5, q4\n" \
        "esp.andq q5, q5, q6\n" \
        "esp.xorq q4, q4, q5\n" \
        "esp.vst.128.ip q4, %[c], 16\n"
#define ZEILE(PUNKTE) \
        "esp.vldbc.32.ip q0, %[anfang], 0\n" \
        "esp.vld.128.ip q1, %[k], 16\n" \
        "esp.vadd.s32 q0, q0, q1\n" \
        "esp.vldbc.32.ip q1, %[k], 0\n" \
        "esp.vld.128.ip q6, %[links], 0\n" \
        "esp.vadd.s32 q1, q0, q1\n" \
        TIEFEN \
        "esp.andq q5, q5, q6\n" \
        "beqz %[n], 2f\n" \
        "1:\n" \
        PUNKTE \
        TIEFEN \
        "addi %[n], %[n], -1\n" \
        "bnez %[n], 1b\n" \
        "2:\n" \
        "esp.vld.128.ip q6, %[rechts], 0\n" \
        "esp.andq q6, q6, q5\n" \
        "esp.xorq q5, q5, q6\n" \
        PUNKTE
    for (;;) {
        int x0 = (int32_t)(xl + 0xFFFF) >> 16, x1 = (int32_t)(xr + 0xFFFF) >> 16;
        x0 = x0 < 0 ? 0 : x0;
        x1 = x1 > breite ? breite : x1;
        if (x0 < x1) {
            const int g = x0 & ~7;
            const uint32_t zg = zz + g * dz;
            stuecke++;
            punkte += x1 - x0;
            register uint16_t *z_ asm("a0") = z + g;
            register uint16_t *c_ asm("a1") = c + g;
            register const uint32_t *k asm("a2") = e;
            register const uint32_t *anfang asm("a3") = &zg;
            register int n asm("a4") = (x1 - g - 1) >> 3;
            register const int16_t *links asm("a5") = punkte_ab[x0 & 7];
            register const int16_t *rechts asm("t3") = punkte_ab[((x1 - 1) & 7) + 1];
            if (halb) {
                register const uint16_t *m asm("t4") = misch;
                register int eins asm("t5") = 1;
                asm volatile(ZEILE(MISCHEN)
                    : [z] "+r"(z_), [c] "+r"(c_), [k] "+r"(k), [n] "+r"(n), [m] "+r"(m)
                    : [anfang] "r"(anfang), [links] "r"(links), [rechts] "r"(rechts), [eins] "r"(eins)
                    : "memory");
            } else {
                asm volatile(ZEILE(DECKEN)
                    : [z] "+r"(z_), [c] "+r"(c_), [k] "+r"(k), [n] "+r"(n)
                    : [anfang] "r"(anfang), [links] "r"(links), [rechts] "r"(rechts)
                    : "memory");
            }
        }
        if (++y >= ende) break;
        xl += l->d;
        xr += r->d;
        if (y == p->links_unten) xl = (++l)->x;
        if (y == p->rechts_unten) xr = (++r)->x;
        zz += p->dzdy;
        z += breite;
        c += breite;
    }
#undef TIEFEN
#undef DECKEN
#undef MISCHEN
#undef ZEILE
    gezeichnet[0] += stuecke;
    gezeichnet[1] += punkte;
}
