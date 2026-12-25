// Z77: FAT-Partition `daten` übersteht Reset und Stromausfall beim
// Schreiben. FATFS überschreibt Dateitabelle und Ordner sektorweise an Ort
// und Stelle; diese Sektoren gehen hier zuerst ins Journal (kern::journal,
// Anbindung in firmware/src/daten.rs). Beides schreibt FATFS aus seinem
// Fenster `win`, Dateiinhalt aus anderen Puffern (FF_FS_TINY = 0). Inhalt
// braucht das Journal nicht: Wichtige Dateien entstehen neu als `.neu` und
// werden dann umbenannt. Auch die zweite Dateitabelle nicht: FATFS liest
// sie nie, und der Start ergänzt sie. Das schont die 13 Plätze.
#include "diskio_impl.h"
#include "diskio_wl.h"
#include "esp_partition.h"
#include "ff.h"
#include "wear_levelling.h"

#if FF_FS_TINY
#error "Dateiinhalt liefe durch dasselbe Fenster wie Ordner und Dateitabelle"
#endif

extern int esp32os_journal_sichern(unsigned sektor, const unsigned char *daten);
extern void esp32os_journal_fertig(int satz);

static wl_handle_t s_wl = WL_INVALID_HANDLE;
static const FATFS *s_fs;

// Dateitabelle 1 oder Ordner?
static bool verwaltung(const BYTE *daten, DWORD sektor)
{
    DWORD zweite = s_fs->fatbase + s_fs->fsize;
    return daten == s_fs->win && !(s_fs->n_fats == 2 && sektor >= zweite && sektor < zweite + s_fs->fsize);
}

static DSTATUS bereit(BYTE pdrv) { return 0; }

static DRESULT lesen(BYTE pdrv, BYTE *ziel, DWORD sektor, UINT anzahl)
{
    size_t g = wl_sector_size(s_wl);
    return wl_read(s_wl, sektor * g, ziel, anzahl * g) == ESP_OK ? RES_OK : RES_ERROR;
}

static DRESULT schreiben(BYTE pdrv, const BYTE *daten, DWORD sektor, UINT anzahl)
{
    size_t g = wl_sector_size(s_wl);
    int satz = anzahl == 1 && g == 4096 && verwaltung(daten, sektor) ? esp32os_journal_sichern(sektor, daten) : -1;
    esp_err_t e = wl_erase_range(s_wl, sektor * g, anzahl * g);
    if (e == ESP_OK)
        e = wl_write(s_wl, sektor * g, daten, anzahl * g);
    // bei einem Fehler bleibt der Satz offen: der nächste Start holt ihn nach
    if (satz >= 0 && e == ESP_OK)
        esp32os_journal_fertig(satz);
    return e == ESP_OK ? RES_OK : RES_ERROR;
}

static DRESULT steuern(BYTE pdrv, BYTE befehl, void *wert)
{
    switch (befehl) {
    case CTRL_SYNC:
        return RES_OK;
    case GET_SECTOR_COUNT:
        *(DWORD *)wert = wl_size(s_wl) / wl_sector_size(s_wl);
        return RES_OK;
    case GET_SECTOR_SIZE:
        *(WORD *)wert = wl_sector_size(s_wl);
        return RES_OK;
    default:
        return RES_ERROR;
    }
}

// Nach dem Einbinden: Schreibzugriffe von FATFS über das Journal leiten.
int esp32os_journal_anschliessen(wl_handle_t wl)
{
    static const ff_diskio_impl_t zugriff = { .init = bereit, .status = bereit, .read = lesen, .write = schreiben, .ioctl = steuern };
    BYTE pdrv = ff_diskio_get_pdrv_wl(wl);
    if (pdrv == 0xFF)
        return -1;
    char laufwerk[3] = { (char)('0' + pdrv), ':', 0 };
    FATFS *fs;
    DWORD frei;
    if (f_getfree(laufwerk, &frei, &fs) != FR_OK)
        return -1;
    s_fs = fs;
    s_wl = wl;
    ff_diskio_register(pdrv, &zugriff);
    return 0;
}

// Vor dem Einbinden: Verschleissausgleich allein öffnen und schliessen.
int esp32os_daten_oeffnen(void)
{
    const esp_partition_t *p = esp_partition_find_first(ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_DATA_FAT, "daten");
    return p != NULL && wl_mount(p, &s_wl) == ESP_OK ? 0 : -1;
}

void esp32os_daten_schliessen(void)
{
    wl_unmount(s_wl);
    s_wl = WL_INVALID_HANDLE;
}

int esp32os_daten_lesen(unsigned sektor, unsigned char *ziel)
{
    return wl_read(s_wl, sektor * 4096u, ziel, 4096) == ESP_OK ? 0 : -1;
}

int esp32os_daten_schreiben(unsigned sektor, const unsigned char *daten)
{
    // der Verschleissausgleich rechnet sonst modulo
    if (sektor >= wl_size(s_wl) / 4096u)
        return -1;
    return wl_erase_range(s_wl, sektor * 4096u, 4096) == ESP_OK && wl_write(s_wl, sektor * 4096u, daten, 4096) == ESP_OK ? 0 : -1;
}
