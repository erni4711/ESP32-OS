/* ESP32-OS: microSD-Karte (SDMMC-Slot 0, 4 Bit, feste IO-MUX-Pins des P4)
 * als FAT einhängen. Versorgung optional über den internen LDO-Kanal 4. */
#include <stdbool.h>
#include <string.h>
#include "esp_vfs_fat.h"
#include "diskio_sdmmc.h"
#include "sdmmc_cmd.h"
#include "driver/sdmmc_host.h"
#include "sd_pwr_ctrl_by_on_chip_ldo.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

static sdmmc_card_t* karte;
static sd_pwr_ctrl_handle_t versorgung;
/* Z21: LDO-Kanal liess sich nicht belegen (nur dann lohnt ein Versuch ohne) */
static int ldo_fehlte;

/* Eine beschädigte Karte kann eine Dateitabelle nennen, die grösser ist als
 * die ganze Karte. FatFs rechnet dabei mit 32 Bit und nimmt sie an; Ordner und
 * Dateien lägen dann mitten in der Tabelle, und Schreiben zerstörte sie. */
static bool tabelle_passt(void)
{
    BYTE laufwerk = ff_diskio_get_pdrv_card(karte);
    char ort[] = { (char)('0' + laufwerk), ':', '/', 0 };
    FF_DIR wurzel;
    if (laufwerk == 0xFF || f_opendir(&wurzel, ort) != FR_OK) {
        return true; /* nicht lesbar: meldet sich beim Benutzen */
    }
    const FATFS* fs = wurzel.obj.fs;
    bool passt = (uint64_t)fs->fsize * fs->n_fats <= (uint64_t)(fs->database - fs->fatbase);
    f_closedir(&wurzel);
    return passt;
}

/* Liefert ESP_OK (0) oder einen esp_err_t. */
int esp32os_sd_einbinden(const char* ort, int mit_ldo)
{
    esp_vfs_fat_sdmmc_mount_config_t cfg = {
        .format_if_mount_failed = true,
        .max_files = 8,
        .allocation_unit_size = 16 * 1024,
    };
    sdmmc_host_t host = SDMMC_HOST_DEFAULT();
    host.slot = SDMMC_HOST_SLOT_0;
    host.max_freq_khz = SDMMC_FREQ_HIGHSPEED;
    if (mit_ldo && !versorgung) {
        sd_pwr_ctrl_ldo_config_t ldo = { .ldo_chan_id = 4 };
        esp_err_t e = sd_pwr_ctrl_new_on_chip_ldo(&ldo, &versorgung);
        if (e != ESP_OK) {
            versorgung = NULL;
            ldo_fehlte = 1;
            return e;
        }
    }
    /* Z21: ohne LDO wirklich ohne Versorgungssteuerung (vorher war der
     * zweite Versuch derselbe wie der erste) */
    host.pwr_ctrl_handle = mit_ldo ? versorgung : NULL;
    sdmmc_slot_config_t slot = SDMMC_SLOT_CONFIG_DEFAULT();
    slot.width = 4;
    esp_err_t e = esp_vfs_fat_sdmmc_mount(ort, &host, &slot, &cfg, &karte);
    if (e == ESP_OK && !tabelle_passt()) {
        esp_vfs_fat_sdcard_unmount(ort, karte);
        karte = NULL;
        e = ESP_FAIL;
    }
    return e;
}

/* 1, wenn der letzte Versuch mit LDO schon am Belegen des Kanals scheiterte. */
int esp32os_sd_ldo_fehlte(void)
{
    return ldo_fehlte;
}

/* SD-Versorgung über LDO-Kanal 4 für `ms` Millisekunden ausschalten
 * (Wiederherstellung nach gescheitertem Einhängen, Extremtest 6.12.): Der
 * Kanal wird freigegeben – ohne weiteren Nutzer schaltet ESP-IDF ihn ab –
 * und beim nächsten esp32os_sd_einbinden(…, 1) neu belegt. */
void esp32os_sd_versorgung_aus(int ms)
{
    if (!versorgung) {
        sd_pwr_ctrl_ldo_config_t ldo = { .ldo_chan_id = 4 };
        if (sd_pwr_ctrl_new_on_chip_ldo(&ldo, &versorgung) != ESP_OK) {
            versorgung = NULL;
            return;
        }
    }
    sd_pwr_ctrl_del_on_chip_ldo(versorgung);
    versorgung = NULL;
    vTaskDelay(pdMS_TO_TICKS(ms));
}

/* Kartengrösse in MB (0 = keine Karte). */
unsigned esp32os_sd_mb(void)
{
    if (!karte) {
        return 0;
    }
    return (unsigned)(((unsigned long long)karte->csd.capacity * karte->csd.sector_size) >> 20);
}

/* Speicherplatz eines FAT-Einhängepunkts (SD oder interne Partition) für die
 * Einstellungen (P3): Gesamt und frei in Bytes. 0 = ok. */
int esp32os_fat_info(const char* ort, uint64_t* gesamt, uint64_t* frei)
{
    /* (FAT merkt sich den freien Platz: Auch von einer Karte, die nicht mehr
     * steckt, wüsste es ihn) */
    if (karte && strcmp(ort, "/sdcard") == 0 && sdmmc_get_status(karte) != ESP_OK) {
        return ESP_ERR_NOT_FOUND;
    }
    return esp_vfs_fat_info(ort, gesamt, frei);
}
