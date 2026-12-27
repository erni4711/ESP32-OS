// Das Netz wartet, solange ein Bild entsteht.
//
// Ein Download holt über SDIO bis zu 3 MB/s in den PSRAM und verarbeitet sie
// dort. Das verdrängt den Cache, aus dem gerade gezeichnet wird: Ein Bild
// dauerte 18 statt 14 ms und kam zu spät. Darum holt der WLAN-Treiber sein
// nächstes Paket erst nach dem Bild ab, höchstens aber 12 ms später – der C6
// behält es so lange. Zwischen den Bildern und im Stand läuft alles wie immer.
//
// In einer Bewegung mit teuren Bildern genügt das nicht: Nach jedem Bild lag
// ein ganzer Schwung bereit (bis zu 14 Pakete), und den verarbeitete das Netz
// neben dem nächsten Bild. Bei 25 MBit/s kam so jedes vierte zu spät. Dort
// holt der Treiber nur alle 80 ms etwas ab, am Ende eines Bildes; der Absender
// (TCP) passt sich an, und nach der Bewegung geht es mit voller Rate weiter.
#include <stdatomic.h>
#include <stdbool.h>
#include "esp_err.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "sdmmc_cmd.h"

#define HOECHSTENS_MS 12
#define TEUER_US 9000 // daneben hat das Netz keinen Platz mehr
#define FOLGE_US 5000 // so bald beginnt in einer Bewegung das nächste Bild
#define ABSTAND_US 80000 // zwischen zwei Abholungen in einer Bewegung

static StaticSemaphore_t s_speicher;
static _Atomic(SemaphoreHandle_t) s_frei;
static atomic_bool s_bild;
static atomic_bool s_wartet;
static atomic_bool s_teuer; // das letzte Bild
static _Atomic uint32_t s_beginn, s_ende; // des letzten Bildes (us)

// Aus der Bildschleife: ein Bild beginnt (true) oder ist fertig (false).
void esp32os_bild_entsteht(bool ja)
{
    if (!atomic_load(&s_frei)) {
        atomic_store(&s_frei, xSemaphoreCreateBinaryStatic(&s_speicher));
    }
    uint32_t jetzt = (uint32_t)esp_timer_get_time();
    if (ja) {
        atomic_store(&s_beginn, jetzt);
    } else {
        atomic_store(&s_teuer, jetzt - atomic_load(&s_beginn) > TEUER_US);
        atomic_store(&s_ende, jetzt);
    }
    atomic_store(&s_bild, ja);
    if (!ja && atomic_load(&s_wartet)) {
        xSemaphoreGive(atomic_load(&s_frei));
    }
}

// Nur der WLAN-Treiber liest Blöcke über SDIO (Linkeroption --wrap, siehe
// CMakeLists.txt); eine SD-Karte geht andere Wege.
esp_err_t __real_sdmmc_io_read_blocks(sdmmc_card_t *karte, uint32_t funktion, uint32_t adresse, void *ziel, size_t laenge);
esp_err_t __wrap_sdmmc_io_read_blocks(sdmmc_card_t *karte, uint32_t funktion, uint32_t adresse, void *ziel, size_t laenge)
{
    static uint32_t zuletzt; // (nur ein Faden liest)
    SemaphoreHandle_t frei = atomic_load(&s_frei);
    if (frei) {
        uint32_t ab = (uint32_t)esp_timer_get_time();
        atomic_store(&s_wartet, true);
        for (;;) {
            uint32_t jetzt = (uint32_t)esp_timer_get_time();
            bool bild = atomic_load(&s_bild), teuer = atomic_load(&s_teuer);
            uint32_t her = jetzt - zuletzt;
            bool genug = jetzt - ab >= HOECHSTENS_MS * 1000 && (!teuer || her >= ABSTAND_US + HOECHSTENS_MS * 1000);
            if (teuer && her < ABSTAND_US) {
                // (nach dem letzten Bild einer Bewegung kommt so bald keines)
                if (!bild && (int32_t)(jetzt - atomic_load(&s_ende)) >= FOLGE_US) {
                    break;
                }
            } else if (!bild || genug) {
                break;
            }
            // (ein altes Zeichen dreht nur eine Runde mehr)
            xSemaphoreTake(frei, pdMS_TO_TICKS(bild ? HOECHSTENS_MS : 2));
        }
        atomic_store(&s_wartet, false);
    }
    esp_err_t r = __real_sdmmc_io_read_blocks(karte, funktion, adresse, ziel, laenge);
    zuletzt = (uint32_t)esp_timer_get_time();
    return r;
}
