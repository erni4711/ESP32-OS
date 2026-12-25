/* ESP32-OS, Q2.4: Meldungsleiste oben im Browser (c/meldung.c). */
#ifndef NS_MELDUNG_H
#define NS_MELDUNG_H
#include <stdbool.h>
#include <stddef.h>
#include "utils/errors.h"

struct gui_window;
struct browser_window;
struct fbtk_widget_s;

/* Gründe für einen Hinweis nach dem Laden */
#define NS_MELDUNG_ABGESCHNITTEN 1u
#define NS_MELDUNG_OHNE_JS_SPEICHER 2u
#define NS_MELDUNG_OHNE_JS_LANGSAM 4u

/* gui.c-Kopie: Leiste je Fenster anlegen/verschieben/entfernen */
void ns_meldung_anlegen(struct gui_window *gw, struct fbtk_widget_s *fenster, int y, int breite);
void ns_meldung_lage(struct gui_window *gw, int y, int breite);
void ns_meldung_weg(struct gui_window *gw);
/* kurzer Hinweis, wenn sonst nichts zu melden ist */
void ns_meldung_kurz(struct gui_window *gw, const char *text);
/* gui.c-Kopie (Throbber): Laden beginnt/endet */
void ns_meldung_laden(struct gui_window *gw, struct browser_window *bw, bool an);
/* abruf.c, ohne_js.c: Grund merken; abruf.c: geladene Bytes */
void ns_meldung_merken(unsigned grund);
void ns_meldung_bytes(size_t n);
/* abruf.c: HTML nach `grenze` Bytes abgeschnitten (Hinweis nach dem Laden) */
void ns_meldung_abgeschnitten(size_t grenze);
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
