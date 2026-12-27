//
// Anbindung von doomgeneric an die Spielekonsole (Pudding-Panik-Projekt).
// Copyright(C) 2026 – GPL-2.0-or-later wie der übrige Doom-Code hier.
//
// * WAD aus dem Speicher: Die Firmware kopiert DOOM1.WAD aus der Flash-
//   Partition in den PSRAM; Doom liest die Lumps direkt von dort (`mapped`).
// * Soundeffekte: DMX-Samples (8 Bit, meist 11025 Hz) gehen unverändert an
//   den Mischer in Rust (läuft auf dem Ton-Kern).
// * Musik: MUS-Daten gehen an den Musik-Spieler in Rust.
// * Maus/Ereignisse: Rust meldet Drehen und Laufen als Maus-Ereignis.
//

#include <stdlib.h>
#include <string.h>

#include "d_event.h"
#include "doomstat.h"
#include "doomtype.h"
#include "i_sound.h"
#include "w_file.h"
#include "w_wad.h"
#include "z_zone.h"

// --- in Rust umgesetzt ------------------------------------------------------

extern int DG_WadDaten(const char *pfad, const unsigned char **daten, unsigned int *laenge);
extern void DG_TonStart(int kanal, const unsigned char *daten, unsigned int laenge, int rate, int vol, int sep);
extern void DG_TonStopp(int kanal);
extern int DG_TonLaeuft(int kanal);
extern void DG_TonParameter(int kanal, int vol, int sep);
extern void DG_MusikStart(const unsigned char *daten, unsigned int laenge, int schleife);
extern void DG_MusikStopp(void);
extern int DG_MusikLaeuft(void);
extern void DG_MusikLautstaerke(int vol);
extern void DG_MusikPause(int pause);

// Von i_sound.c erwartet (sonst in i_sdlsound.c), hier ohne Bedeutung.
int use_libsamplerate = 0;
float libsamplerate_scale = 0.65f;

// --- WAD aus dem Speicher -----------------------------------------------------

extern wad_file_class_t mem_wad_file;

static wad_file_t *W_Mem_OpenFile(char *path)
{
    const unsigned char *daten;
    unsigned int laenge;
    wad_file_t *result;

    if (!DG_WadDaten(path, &daten, &laenge))
    {
        return NULL;
    }
    result = Z_Malloc(sizeof(wad_file_t), PU_STATIC, 0);
    result->file_class = &mem_wad_file;
    result->mapped = (byte *) daten;
    result->length = laenge;
    return result;
}

static void W_Mem_CloseFile(wad_file_t *wad)
{
    Z_Free(wad);
}

static size_t W_Mem_Read(wad_file_t *wad, unsigned int offset, void *buffer, size_t buffer_len)
{
    if (offset >= wad->length)
    {
        return 0;
    }
    if (buffer_len > wad->length - offset)
    {
        buffer_len = wad->length - offset;
    }
    memcpy(buffer, wad->mapped + offset, buffer_len);
    return buffer_len;
}

wad_file_class_t mem_wad_file =
{
    W_Mem_OpenFile,
    W_Mem_CloseFile,
    W_Mem_Read,
};

boolean DG_MemDateiExistiert(char *pfad)
{
    const unsigned char *daten;
    unsigned int laenge;
    return DG_WadDaten(pfad, &daten, &laenge) != 0;
}

// --- Maus und Steuerknüppel ---------------------------------------------------

// Z21: Laufen per Knüppel, in G_BuildTiccmd je Tic auf `forward` addiert –
// nicht mehr als Maus-y: das hing am Regler „Mouse Sensitivity“ (0,5- bis
// 1,4-faches Tempo) und galt nur im ersten von mehreren nachgeholten Tics.
int dg_lauf;

// Drehen (dx, Maus-Einheiten), Laufen (dy, + = vorwärts).
void DG_Maus(int dx, int dy)
{
    dg_lauf = dy;
    if (dx == 0) return;
    event_t ev;
    ev.type = ev_mouse;
    ev.data1 = 0;
    ev.data2 = dx;
    ev.data3 = 0;
    ev.data4 = 0;
    D_PostEvent(&ev);
}

// Laufen anhalten (Menü, Zwischenbild).
void DG_Lauf(int dy)
{
    dg_lauf = dy;
}

// Prüfhilfe: Vorwärtswert des letzten Spielerbefehls.
int DG_LetzterVorwaerts(void)
{
    return players[consoleplayer].cmd.forwardmove;
}

// --- Soundeffekte -------------------------------------------------------------

static snddevice_t sound_devices[] =
{
    SNDDEVICE_SB,
    SNDDEVICE_PAS,
    SNDDEVICE_GUS,
    SNDDEVICE_WAVEBLASTER,
    SNDDEVICE_SOUNDCANVAS,
    SNDDEVICE_AWE32,
};

static boolean use_prefix;

static boolean K_InitSound(boolean use_sfx_prefix)
{
    use_prefix = use_sfx_prefix;
    return true;
}

static void K_ShutdownSound(void)
{
}

static int K_GetSfxLumpNum(sfxinfo_t *sfx)
{
    char name[16];

    if (sfx->link != NULL)
    {
        sfx = sfx->link;
    }
    if (use_prefix)
    {
        name[0] = 'd';
        name[1] = 's';
        strncpy(name + 2, sfx->name, 8);
    }
    else
    {
        strncpy(name, sfx->name, 8);
    }
    name[10] = '\0';
    return W_CheckNumForName(name);
}

static void K_UpdateSound(void)
{
}

static void K_UpdateSoundParams(int channel, int vol, int sep)
{
    DG_TonParameter(channel, vol, sep);
}

static int K_StartSound(sfxinfo_t *sfx, int channel, int vol, int sep)
{
    int lump = sfx->lumpnum;
    const byte *data;
    unsigned int lumplen, length;
    int rate;

    if (lump < 0)
    {
        return -1;
    }
    data = W_CacheLumpNum(lump, PU_STATIC);
    lumplen = W_LumpLength(lump);
    // DMX-Kopf: 3, 0, Abtastrate (16 Bit), Länge (32 Bit); DMX überspringt
    // die ersten und letzten 16 Samples.
    if (lumplen < 8 || data[0] != 0x03 || data[1] != 0x00)
    {
        return -1;
    }
    rate = (data[3] << 8) | data[2];
    length = ((unsigned int) data[7] << 24) | (data[6] << 16) | (data[5] << 8) | data[4];
    if (length > lumplen - 8 || length <= 48)
    {
        return -1;
    }
    DG_TonStart(channel, data + 8 + 16, length - 32, rate, vol, sep);
    return channel;
}

static void K_StopSound(int channel)
{
    DG_TonStopp(channel);
}

static boolean K_SoundIsPlaying(int channel)
{
    return DG_TonLaeuft(channel) != 0;
}

static void K_CacheSounds(sfxinfo_t *sounds, int num_sounds)
{
}

sound_module_t DG_sound_module =
{
    sound_devices,
    arrlen(sound_devices),
    K_InitSound,
    K_ShutdownSound,
    K_GetSfxLumpNum,
    K_UpdateSound,
    K_UpdateSoundParams,
    K_StartSound,
    K_StopSound,
    K_SoundIsPlaying,
    K_CacheSounds,
};

// --- Musik --------------------------------------------------------------------

static snddevice_t music_devices[] =
{
    SNDDEVICE_PAS,
    SNDDEVICE_GUS,
    SNDDEVICE_WAVEBLASTER,
    SNDDEVICE_SOUNDCANVAS,
    SNDDEVICE_GENMIDI,
    SNDDEVICE_AWE32,
    SNDDEVICE_SB,
    SNDDEVICE_ADLIB,
};

typedef struct
{
    const unsigned char *data;
    int len;
} song_t;

static boolean K_InitMusic(void)
{
    return true;
}

static void K_ShutdownMusic(void)
{
    DG_MusikStopp();
}

static void K_SetMusicVolume(int volume)
{
    DG_MusikLautstaerke(volume);
}

static void K_PauseMusic(void)
{
    DG_MusikPause(1);
}

static void K_ResumeMusic(void)
{
    DG_MusikPause(0);
}

static void *K_RegisterSong(void *data, int len)
{
    song_t *s = malloc(sizeof(song_t));
    if (s != NULL)
    {
        s->data = data;
        s->len = len;
    }
    return s;
}

static void K_UnRegisterSong(void *handle)
{
    free(handle);
}

static void K_PlaySong(void *handle, boolean looping)
{
    song_t *s = handle;
    if (s != NULL)
    {
        DG_MusikStart(s->data, (unsigned int) s->len, looping);
    }
}

static void K_StopSong(void)
{
    DG_MusikStopp();
}

static boolean K_MusicIsPlaying(void)
{
    return DG_MusikLaeuft() != 0;
}

static void K_PollMusic(void)
{
}

music_module_t DG_music_module =
{
    music_devices,
    arrlen(music_devices),
    K_InitMusic,
    K_ShutdownMusic,
    K_SetMusicVolume,
    K_PauseMusic,
    K_ResumeMusic,
    K_RegisterSong,
    K_UnRegisterSong,
    K_PlaySong,
    K_StopSong,
    K_MusicIsPlaying,
    K_PollMusic,
};

// --- Zustand für die Touch-Steuerung -------------------------------------------

#include "doomkeys.h"
#include "doomstat.h"
#include "m_config.h"
#include "m_controls.h"
#include "p_saveg.h"

// Spiegel der Menü-Strukturen aus m_menu.c (dort nicht im Header).
typedef struct
{
    short status;
    char name[10];
    void (*routine)(int choice);
    char alphaKey;
} k_menuitem_t;

typedef struct k_menu_s
{
    short numitems;
    struct k_menu_s *prevMenu;
    k_menuitem_t *menuitems;
    void (*routine)(void);
    short x;
    short y;
    short lastOn;
} k_menu_t;

extern k_menu_t *currentMenu;
extern short itemOn;
extern boolean menuactive;
extern int messageToPrint;
extern boolean messageNeedsInput;
extern int saveStringEnter;
extern int saveSlot;
extern char savegamestrings[10][SAVESTRINGSIZE];
extern int mouseSensitivity;

#define K_LINEHEIGHT 16

// 0 = im Level, 1 = Menü, 2 = Meldung (beliebige Taste), 3 = Ja/Nein-Frage,
// 4 = Spielstand-Name wird eingegeben, 5 = Titel/Demo/Zwischenbild/Abspann.
int DG_Modus(void)
{
    if (messageToPrint)
    {
        return messageNeedsInput ? 3 : 2;
    }
    if (saveStringEnter)
    {
        return 4;
    }
    if (menuactive)
    {
        return 1;
    }
    if (gamestate != GS_LEVEL || demoplayback)
    {
        return 5;
    }
    return 0;
}

// Tipp ins Menü bei (x, y) in Doom-Koordinaten (320×200): wählt den Eintrag.
// Rückgabe: 1 = bestätigen (Enter), 2 = Schieber kleiner, 3 = Schieber
// grösser, 0 = nur ausgewählt bzw. nichts getroffen.
int DG_MenueTipp(int x, int y)
{
    int i;
    k_menu_t *m = currentMenu;

    if (!menuactive || m == NULL || y < m->y)
    {
        return 0;
    }
    i = (y - m->y) / K_LINEHEIGHT;
    if (i >= m->numitems)
    {
        return 0;
    }
    if (m->menuitems[i].status == -1)
    {
        // Zeile unter einem Schieber: die Skala selbst.
        if (i > 0 && m->menuitems[i - 1].status == 2)
        {
            itemOn = i - 1;
            return x < m->x + 64 ? 2 : 3;
        }
        return 0;
    }
    itemOn = i;
    return m->menuitems[i].status == 2 ? 0 : 1;
}

// Spielstand wird benannt und der Name ist noch leer?
int DG_SpeicherNameLeer(void)
{
    return saveStringEnter && savegamestrings[saveSlot][0] == '\0';
}

// Episode und Karte (für den Namen eines Spielstands).
int DG_Level(void)
{
    return gameepisode * 10 + gamemap;
}

// Nach dem Laden der Konfiguration: Tasten und Laufen für den Touchscreen.
void DG_Einstellen(void)
{
    key_nextweapon = KEY_INS;
    key_prevweapon = KEY_DEL;
    // "joyb_speed = 31"-Trick: immer rennen.
    joybspeed = 29;
}

// ---- Weiterspielen nach der Home-Taste: Beim Verlassen sichert Doom selbst
// auf Platz 8 (das Menü zeigt 0-5, der Speichertest nimmt 6 und 7), beim
// Start geht es dort weiter, angehalten im Menü.
#include <stdio.h>
#include "d_main.h"
#include "g_game.h"
#include "nur_lesen.h"

#define K_AUTO 8
#define K_AUTO_LAEDT 9
// (wie SAVEGAME_EOF in p_saveg.c)
#define K_ENDE 0x1d

extern boolean usergame;
extern boolean advancedemo;
extern boolean sendsave;
extern int vanilla_savegame_limit;
void G_DoLoadLevel(void);
void G_DoWorldDone(void);
void G_DoLoadGame(void);
void G_DoSaveGame(void);
void M_StartControlPanel(void);

void DG_AutoSichern(void)
{
    int grenze = vanilla_savegame_limit;

    if (DG_Gesperrt())
    {
        return;
    }
    M_SaveDefaults();
    if (!usergame || gamestate == GS_FINALE)
    {
        // Titel, Partie beendet oder durchgespielt: nichts weiterzuspielen
        remove(P_SaveGameFile(K_AUTO));
        return;
    }
    if (gamestate == GS_INTERMISSION)
    {
        // Level geschafft: gleich an den Anfang des nächsten
        G_DoWorldDone();
    }
    else if (gamestate == GS_LEVEL && players[consoleplayer].playerstate != PST_LIVE)
    {
        // tot: das Level von vorn, wie nach einem Druck auf „Benutzen“
        G_DoLoadLevel();
    }
    if (gamestate != GS_LEVEL)
    {
        return;
    }
    // (ein grosser Stand soll nicht mit I_Error enden)
    vanilla_savegame_limit = 0;
    G_SaveGame(K_AUTO, "AUTO");
    sendsave = false;
    G_DoSaveGame();
    vanilla_savegame_limit = grenze;
}

void DG_AutoLaden(void)
{
    char auto_pfad[256], laedt[256], alt[256];
    FILE *f;
    int ende = -1;

    if (DG_Gesperrt())
    {
        return;
    }
    // Fiel beim Speichern der Strom aus, bevor der neue Stand an seinem Platz
    // war (G_DoSaveGame), gilt der vorige wieder.
    for (int i = 0; i <= K_AUTO; i++)
    {
        const char *pfad = P_SaveGameFile(i);
        snprintf(alt, sizeof alt, "%s.alt", pfad);
        f = fopen(pfad, "rb");
        if (f == NULL)
        {
            rename(alt, pfad);
        }
        else
        {
            fclose(f);
            remove(alt);
        }
    }
    snprintf(auto_pfad, sizeof auto_pfad, "%s", P_SaveGameFile(K_AUTO));
    snprintf(laedt, sizeof laedt, "%s", P_SaveGameFile(K_AUTO_LAEDT));
    f = fopen(auto_pfad, "rb");
    if (f == NULL)
    {
        return;
    }
    if (fseek(f, -1, SEEK_END) == 0)
    {
        ende = fgetc(f);
    }
    fclose(f);
    // Beim Laden heisst die Datei anders: Bringt sie Doom doch zum Absturz,
    // beginnt der nächste Start im Titel statt wieder hier.
    remove(laedt);
    if (rename(auto_pfad, laedt) != 0 || ende != K_ENDE)
    {
        return;
    }
    advancedemo = false;
    G_LoadGame(laedt);
    G_DoLoadGame();
    if (gamestate != GS_LEVEL || !usergame)
    {
        D_StartTitle();
        return;
    }
    rename(laedt, auto_pfad);
    M_StartControlPanel();
}

// ---- Entwicklungs-Build DOOM_SPEICHERTEST (Flash-Sperre, 22.11.): neues
// Spiel E1M1, dann während das Level läuft 8-mal alle 2 s speichern
// (Spielstand 0..5 im Wechsel), jeden Spielstand auf der FAT-Partition
// prüfen (Datei vorhanden, Grösse > 0), danach Doom regulär beenden.
// Wird je Tic aufgerufen; `tic` = Tics seit dem Start.
#include <sys/stat.h>

void DG_Beenden(void);

int DG_Speichertest(int tic)
{
    static int start_tic = -1, naechster, n, wartet = -1;
    if (start_tic < 0) {
        if (tic < 350)
            return 0; // 10 s Titel abwarten
        G_DeferedInitNew(sk_medium, 1, 1);
        start_tic = tic;
        naechster = tic + 140;
        printf("Doom-Speichertest: neues Spiel E1M1\n");
        return 0;
    }
    if (wartet >= 0 && gameaction == ga_nothing) {
        struct stat st;
        char *pfad = P_SaveGameFile(wartet);
        int ok = stat(pfad, &st) == 0 && st.st_size > 0;
        printf("Doom-Speichertest: Spielstand %d (%s) %s, %ld Byte, Level %d, Modus %d\n", n, pfad,
               ok ? "gespeichert" : "FEHLT", ok ? (long)st.st_size : 0L, DG_Level(), DG_Modus());
        wartet = -1;
        if (n == 8) {
            /* Z21: die Testplätze wieder wegräumen */
            remove(P_SaveGameFile(6));
            remove(P_SaveGameFile(7));
            printf("Doom-Speichertest: fertig, 8 Spielstände ohne Absturz – Doom beendet\n");
            DG_Beenden();
            return 1;
        }
    }
    if (wartet < 0 && tic >= naechster && gamestate == GS_LEVEL && gameaction == ga_nothing) {
        static char name[SAVESTRINGSIZE];
        n++;
        snprintf(name, sizeof name, "TEST %d", n);
        /* Z21: nur die Plätze 6 und 7 (das Menü zeigt 0–5) – vorher
           überschrieb der Test die echten Spielstände des Nutzers */
        wartet = 6 + (n - 1) % 2;
        G_SaveGame(wartet, name);
        naechster = tic + 70;
    }
    return 0;
}
