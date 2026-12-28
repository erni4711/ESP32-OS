/* ESP32-OS: Absturzmerker (D12). Der Panic-Handler von ESP-IDF wird per
 * Linker (--wrap=esp_panic_handler) umhüllt: vor dem Neustart Name des
 * abstürzenden Tasks (= Programmname) und Grund im RTC-Speicher ablegen,
 * der einen Software-Neustart übersteht. Nach dem Neustart zeigt der
 * Desktop die Meldung. */
#include <string.h>
#include "esp_attr.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include <stdbool.h>
#include <stdint.h>
#include "esp_private/panic_internal.h"
#include "esp_private/cache_utils.h"
#include "esp_private/hw_stack_guard.h"
#include "esp_memory_utils.h"
#include "riscv/rvruntime-frames.h"
#include "riscv/rv_utils.h"
#include "soc/soc_caps.h"
#include "esp_cpu.h"
#include "esp_rom_sys.h"
#include "hal/assist_debug_hal.h"

#define MERKER 0x4F534352u /* "OSCR" */

/* M1: Speicherstand (KB) und Laufzeit (s) – laufend von der Speicherwacht
 * (speicherwacht.rs, jede Sekunde), beim Absturz in den Merker kopiert */
typedef struct {
    uint32_t intern, intern_block, psram, psram_block, sekunden;
} speicherstand_t;

/* Wo es geschah: Befehl, Rücksprung, Stapelzeiger, Anfang des Stapels und die
 * Codeadressen darauf (0 = keine mehr) */
#define SPUR 28

typedef struct {
    uint32_t merker;
    uint32_t spur[SPUR];
    char name[24];
    char grund[64];
    uint32_t stand_gueltig;
    speicherstand_t stand;
} absturz_t;

RTC_NOINIT_ATTR static absturz_t absturz;
/* nicht im RTC: nach jedem Start neu (Wert vom letzten Lauf zählt nicht) */
static volatile speicherstand_t stand;
static volatile uint32_t stand_da;

void esp32os_speicher_merken(uint32_t intern, uint32_t intern_block, uint32_t psram, uint32_t psram_block, uint32_t sekunden)
{
    stand.intern = intern;
    stand.intern_block = intern_block;
    stand.psram = psram;
    stand.psram_block = psram_block;
    stand.sekunden = sekunden;
    stand_da = 1;
}

/* Speicherstand beim letzten Absturz (vor esp32os_absturz_holen lesen).
 * 1 = vorhanden. */
int esp32os_absturz_speicher(uint32_t* aus)
{
    if (absturz.merker != MERKER || absturz.stand_gueltig != MERKER) {
        return 0;
    }
    aus[0] = absturz.stand.intern;
    aus[1] = absturz.stand.intern_block;
    aus[2] = absturz.stand.psram;
    aus[3] = absturz.stand.psram_block;
    aus[4] = absturz.stand.sekunden;
    return 1;
}

extern void __real_esp_panic_handler(panic_info_t* info);

static void kopieren(char* z, size_t n, const char* q)
{
    size_t i = 0;
    if (q) {
        for (; i + 1 < n && q[i]; i++) {
            z[i] = q[i];
        }
    }
    z[i] = 0;
}

/* Auch ohne Panik: Grund für einen Neustart, den der Desktop danach zeigt. */
void esp32os_absturz_merken(const char* name, const char* grund)
{
    kopieren(absturz.name, sizeof absturz.name, name);
    kopieren(absturz.grund, sizeof absturz.grund, grund);
    absturz.spur[0] = 0;
    if (stand_da) {
        absturz.stand.intern = stand.intern;
        absturz.stand.intern_block = stand.intern_block;
        absturz.stand.psram = stand.psram;
        absturz.stand.psram_block = stand.psram_block;
        absturz.stand.sekunden = stand.sekunden;
        absturz.stand_gueltig = MERKER;
    } else {
        absturz.stand_gueltig = 0;
    }
    absturz.merker = MERKER;
}

static int stapel_lesen(const RvExcFrame* f, uint32_t* aus, int hoechstens);

void __wrap_esp_panic_handler(panic_info_t* info)
{
    const char* n = pcTaskGetName(NULL);
    esp32os_absturz_merken(n ? n : "?", info && info->reason ? info->reason : "?");
    if (info && info->frame) {
        const RvExcFrame* f = info->frame;
        absturz.spur[1] = f->ra;
        absturz.spur[2] = f->sp;
        absturz.spur[3] = (uint32_t)(uintptr_t)pxTaskGetStackStart(NULL);
        int da = 0;
        if (esp_ptr_in_dram((void*)(uintptr_t)f->sp) || (esp_ptr_external_ram((void*)(uintptr_t)f->sp) && spi_flash_cache_enabled())) {
            da = stapel_lesen(f, absturz.spur + 4, SPUR - 4);
        }
        if (da < SPUR - 4) {
            absturz.spur[4 + da] = 0;
        }
        absturz.spur[0] = f->mepc;
    }
    __real_esp_panic_handler(info);
}

/* Spur des letzten Absturzes (vor esp32os_absturz_holen lesen): Zahl der Werte */
int esp32os_absturz_spur(uint32_t* aus, int n)
{
    if (absturz.merker != MERKER || absturz.spur[0] == 0) {
        return 0;
    }
    int i = 0;
    for (; i < n && i < SPUR && (i < 4 || absturz.spur[i]); i++) {
        aus[i] = absturz.spur[i];
    }
    return i;
}

/* D5 (Absturzschutz): CPU-Ausnahmen kommen über vectors.S zu
 * panic_from_exception = xt_unhandled_exception (per Linker umhüllt, vor dem
 * Anhalten des zweiten Kerns und dem Umstellen der Wächter). Kommt der
 * Fehler aus einem Programm-Faden (nicht aus Kern-Code, nicht geschützt,
 * kein abort(), nicht aus einer Unterbrechung, Cache an), lenkt der Handler
 * den Faden auf esp32os_programm_fehler_ende um und kehrt zurück
 * (_return_from_exception) – nur das Programm endet. Sonst wie bisher:
 * Panik, Neustart, Meldung. Grenzen (PLAN, Abweichungen): kein Schutz des
 * Speichers – was das Programm vorher überschrieben hat, bleibt kaputt. */
extern void __real_xt_unhandled_exception(void* frame);
bool esp32os_programm_fehler_abfangen(uint32_t ursache, uint32_t pc, uint32_t adresse, uint32_t ra);
void esp32os_programm_fehler_ende(void);

/* Fehler im Handler selbst (z. B. kaputte Faden-Daten): nicht noch einmal
 * abfangen, sondern Panik wie bisher (Review 24.11.) */
static volatile bool im_handler[SOC_CPU_CORES_NUM];

/* Waren Unterbrechungen beim Fehler frei? (MPIE, Schwelle auf Grundwert.)
 * Sonst lief das Programm in einem kritischen Abschnitt oder unter einer
 * Sperre – das Ende würde hängen bleiben (Review 24.11.). */
/* Zähler der kritischen Abschnitte von FreeRTOS (port.c, je Kern) */
extern volatile UBaseType_t port_uxCriticalNesting[portNUM_PROCESSORS];

static bool IRAM_ATTR unterbrechungen_frei(const RvExcFrame* f, int kern)
{
    if ((f->mstatus & (1u << 7)) == 0) { /* MPIE */
        return false;
    }
    /* Board 25.11.: die Interrupt-Schwelle (CLIC) stimmte im Ausnahmepfad nie
     * mit RVHAL_INTR_ENABLE_THRESH_CLIC überein – D5 fing so nichts ab.
     * Kritischer Abschnitt (portENTER_CRITICAL, Spinlock) erkennt der Zähler
     * der Verschachtelung zuverlässig. */
    if (port_uxCriticalNesting[kern] != 0) {
        return false;
    }
    return true;
}

/* Absturzsuche (Extremtest 07.12.: Browser-Abstürze in strcmp und
 * lwc__calculate_hash ohne Hinweis auf den Aufrufer): Befehlsadresse,
 * Rücksprung und alle Codeadressen auf dem Stapel des Programms ins Log.
 * Am PC zeigt addr2line damit die Aufrufkette (Wörter ohne Code sind
 * zufällige Werte und fallen dort als „??“ heraus). Nur ROM-Ausgabe, kein
 * Speicher, keine Sperren – läuft im Ausnahme-Handler. */
extern int _text_start, _text_end, _iram_text_start, _iram_text_end;
#define STAPEL_WOERTER 192
#define STAPEL_ADRESSEN 32
/* So weit unter seinem Anfang steht der Stapelzeiger höchstens, wenn der
 * Stapel eben überlief (der Rahmen einer Funktion) */
#define UEBERLAUF 65536u
/* „Ursache“ dafür (prozess.rs), und wie viel Platz das Programm noch bekommt */
#define STAPEL_VOLL 100u
#define STAPEL_NEU 32768u

static bool IRAM_ATTR ist_code(uint32_t w)
{
    return (w & 1u) == 0
        && ((w >= (uint32_t)(uintptr_t)&_text_start && w < (uint32_t)(uintptr_t)&_text_end)
            || (w >= (uint32_t)(uintptr_t)&_iram_text_start && w < (uint32_t)(uintptr_t)&_iram_text_end));
}

static int IRAM_ATTR stapel_lesen(const RvExcFrame* f, uint32_t* aus, int hoechstens)
{
    const uint32_t* s = (const uint32_t*)(uintptr_t)f->sp;
    /* FreeRTOS kennt den Anfang (unteres Ende) des Stapels, nicht seine
     * Grösse: gelesen werden höchstens STAPEL_WOERTER über dem Stapelzeiger
     * (darüber liegt belegter Speicher, Lesen ist harmlos). Liegt der
     * Stapelzeiger knapp darunter, ist der Stapel übergelaufen. */
    const uint32_t* ende = s + STAPEL_WOERTER;
    int n = 0;
    if ((uintptr_t)s + UEBERLAUF < (uintptr_t)pxTaskGetStackStart(NULL) || ((uintptr_t)s & 3)) {
        return 0; /* ganz woanders: nichts lesen */
    }
    for (const uint32_t* w = s; w < ende && n < hoechstens; w++) {
        if (ist_code(*w)) {
            aus[n++] = *w;
        }
    }
    return n;
}

static void IRAM_ATTR rueckverfolgung(const RvExcFrame* f)
{
    uint32_t a[STAPEL_ADRESSEN];
    int n = stapel_lesen(f, a, STAPEL_ADRESSEN);
    esp_rom_printf("Programmfehler: pc %08x ra %08x sp %08x Stapel:", (unsigned)f->mepc, (unsigned)f->ra, (unsigned)f->sp);
    for (int i = 0; i < n; i++) {
        esp_rom_printf(" %08x", (unsigned)a[i]);
    }
    esp_rom_printf("\n");
}

/* K303: Läuft der Stapel eines Programms über, meldet das ein Wächter in der
 * Hardware über eine Unterbrechung (panic_from_isr -> panicHandler), und das
 * ganze Gerät startete neu. Unter denselben
 * Bedingungen wie oben endet jetzt nur das Programm. Auf dem vollen Stapel
 * kann es das nicht mehr: Es geht etwas weiter oben weiter, wo nur noch
 * Aufrufe stehen, zu denen niemand zurückkehrt. Was die Ausnahme selbst unter
 * den Stapel schrieb, landet im Rand, den kern_board.rs dort frei lässt. */
extern void __real_panicHandler(void* frame);
void esp32os_neuer_stapel(void);
__asm__(".section .iram1.esp32os_neuer_stapel,\"ax\"\n"
        ".global esp32os_neuer_stapel\n"
        "esp32os_neuer_stapel:\n"
        "    mv sp, a0\n"
        "    la t0, esp32os_programm_fehler_ende\n"
        "    jr t0\n"
        ".text\n");

void IRAM_ATTR __wrap_panicHandler(void* frame)
{
    RvExcFrame* f = (RvExcFrame*)frame;
    int kern = esp_cpu_get_core_id();
    if (!im_handler[kern] && !g_panic_abort && spi_flash_cache_enabled() && !xPortInterruptedFromISRContext()
        && unterbrechungen_frei(f, kern) && esp_hw_stack_guard_get_fired_cpu() == (uint32_t)kern) {
        uint32_t unten, oben;
        im_handler[kern] = true;
        esp_hw_stack_guard_get_bounds(kern, &unten, &oben);
        bool abgefangen = f->sp < unten && f->sp + UEBERLAUF >= unten
            && esp32os_programm_fehler_abfangen(STAPEL_VOLL, f->mepc, f->sp, f->ra);
        im_handler[kern] = false;
        if (abgefangen) {
            uint32_t mitte = unten + (oben - unten) / 2;
            rueckverfolgung(f);
            /* (der nächste Fadenwechsel schaltet den Wächter wieder ein) */
            esp_hw_stack_guard_monitor_stop();
            assist_debug_hal_sp_int_clear(kern);
            f->a0 = (unten + STAPEL_NEU < mitte ? unten + STAPEL_NEU : mitte) & ~15u;
            f->mepc = (uint32_t)(uintptr_t)esp32os_neuer_stapel;
            return;
        }
    }
    __real_panicHandler(frame);
}

void IRAM_ATTR __wrap_xt_unhandled_exception(void* frame)
{
    RvExcFrame* f = (RvExcFrame*)frame;
    uint32_t c = f->mcause;
    int kern = esp_cpu_get_core_id();
    /* Adress-/Zugriffsfehler und unerlaubter Befehl; nicht ecall/ebreak */
    bool art = c == 0 || c == 1 || c == 2 || c == 4 || c == 5 || c == 6 || c == 7;
    if (art && !im_handler[kern] && !g_panic_abort && spi_flash_cache_enabled() && !xPortInterruptedFromISRContext()
        && unterbrechungen_frei(f, kern)) {
        im_handler[kern] = true;
        bool abgefangen = esp32os_programm_fehler_abfangen(c, f->mepc, f->mtval, f->ra);
        im_handler[kern] = false;
        if (abgefangen) {
            rueckverfolgung(f);
            f->mepc = (uint32_t)(uintptr_t)esp32os_programm_fehler_ende;
            return;
        }
    }
    __real_xt_unhandled_exception(frame);
}

/* 1 = es gab einen Absturz (Name, Grund kopiert, Merker gelöscht), sonst 0. */
int esp32os_absturz_holen(char* name, int nl, char* grund, int gl)
{
    if (absturz.merker != MERKER) {
        return 0;
    }
    kopieren(name, (size_t)nl, absturz.name);
    kopieren(grund, (size_t)gl, absturz.grund);
    absturz.merker = 0;
    return 1;
}
