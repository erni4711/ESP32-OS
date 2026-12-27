/* ESP32-OS, Q2.4: Meldungsleiste oben im Browser (c/meldung.c). */
#ifndef NS_MELDUNG_H
#define NS_MELDUNG_H
#include <stdbool.h>
#include <stddef.h>
#include "utils/errors.h"

struct gui_window;
struct browser_window;
struct nsurl;
struct fbtk_widget_s;

/* Gründe für einen Hinweis nach dem Laden */
#define NS_MELDUNG_ABGESCHNITTEN 1u
#define NS_MELDUNG_OHNE_JS_SPEICHER 2u
#define NS_MELDUNG_OHNE_JS_LANGSAM 4u
#define NS_MELDUNG_LEER 8u

/* gui.c-Kopie: Leiste je Fenster anlegen/verschieben/entfernen */
void ns_meldung_anlegen(struct gui_window *gw, struct fbtk_widget_s *fenster, int y, int breite);
void ns_meldung_lage(struct gui_window *gw, int y, int breite);
void ns_meldung_weg(struct gui_window *gw);
/* kurze Antwort auf einen Tipp: getan bzw. geht nicht */
void ns_meldung_kurz(struct gui_window *gw, const char *text);
void ns_meldung_nicht(struct gui_window *gw, const char *text);
void ns_meldung_pflichtfeld(struct gui_window *gw);
/* download.c: Stand eines Downloads, `weit` = 0–1000, -1 = unbekannt */
#define NS_DL_FEHLER (-2)
#define NS_DL_FERTIG (-3)
void ns_meldung_download(struct gui_window *gw, const char *text, int weit);
/* gui.c-Kopie (Throbber): Laden beginnt/endet */
void ns_meldung_laden(struct gui_window *gw, struct browser_window *bw, bool an);
/* abruf.c, ohne_js.c: Grund merken; abruf.c: geladene Bytes */
void ns_meldung_merken(unsigned grund);
void ns_meldung_bytes(size_t n);
/* abruf.c: HTML nach `grenze` Bytes abgeschnitten, 0: Verbindung weg (Hinweis
 * nach dem Laden); spaet.c: NS_MELDUNG_ANFANG */
#define NS_MELDUNG_ANFANG ((size_t)1 << 31)
void ns_meldung_abgeschnitten(size_t grenze);
/* abruf.c: Antwort ohne Inhalt; ist es die Seite selbst, bliebe sie weiss */
void ns_meldung_leer(struct nsurl *u, long status);
/* browser_window.c-Kopie: Fehler beim Laden */
void ns_meldung_fehler(struct browser_window *bw, nserror code, const char *grund);
/* Text der Leiste zu Fehlercode und Text des Abrufs (Tests) */
const char *ns_meldung_fehlertext(nserror code, const char *text);
/* gui.c-Kopie: nach dem Zeichnen der Seite / Höhe beim Rollen */
void ns_meldung_ueber_seite(struct gui_window *gw);
int ns_meldung_hoehe_bw(struct browser_window *bw);
/* Tests: zuletzt gezeigter Text, Leiste gerade sichtbar */
const char *ns_meldung_text(void);
bool ns_meldung_sichtbar(void);

#endif
