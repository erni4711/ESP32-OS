/* ESP32-OS (Z83): Schrift und Bedienelemente des Browsers (c/aussehen.c,
 * gezeichnet von src/aussehen.rs). */
#ifndef NS_AUSSEHEN_H
#define NS_AUSSEHEN_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "utils/errors.h"

struct plot_font_style;
struct nsfb_s;
struct gui_window;
struct fbtk_widget_s;
struct fbtk_callback_info;

/* Arten der Bedienelemente (src/aussehen.rs, ns_malen) */
enum ns_art {
	NS_ART_GRUND,
	NS_ART_RUND,
	NS_ART_FELD,
	NS_ART_TABS,
	NS_ART_ZEILE,
	NS_ART_KNOPF,
	NS_ART_ROLLEN_V,
	NS_ART_ROLLEN_H,
	NS_ART_MELDUNG,
};

/* Zeichen darauf */
enum ns_zeichen {
	NS_Z_ZURUECK,
	NS_Z_VOR,
	NS_Z_LADEN,
	NS_Z_ZU,
	NS_Z_STERN,
	NS_Z_STERN_VOLL,
	NS_Z_MENUE,
	NS_Z_PLUS,
	NS_Z_KEINS = -1,
};

/* Zustand */
#define NS_ZU_AUS 1u
#define NS_ZU_GEDRUECKT 2u
#define NS_ZU_GEWAEHLT 4u
#define NS_ZU_FEHLER 8u
#define NS_ZU_HINWEIS 16u
#define NS_ZU_FERTIG 32u

/* Breite der Knöpfe in der Werkzeugleiste */
#define NS_KNOPF_BREITE 40

/* src/aussehen.rs */
bool ns_glatt(void);
uint32_t ns_farbe(int welche); /* 0 Schrift, 1 Akzent, 2 Hinweis, 3 Markierung; 0xAABBGGRR */
bool ns_dunkel(void);
/* Z100: Seite zurück vorhanden? (< 0: noch einmal melden) */
void ns_zurueck_melden(int an);
/* Zeichen der Pixelschrift 8 × 16 (Bit 7 links); false = unbekannt */
bool ns_pixel_glyphe(uint32_t c, bool fett, uint8_t *aus);

/* c/eingabe.c: was die Adressleiste von einer Adresse zeigt, und was in ihr
 * steht, wenn sie leer ist */
const char *ns_adresse_zeigen(const char *adresse);
const char *ns_adresse_hinweis(void);
struct browser_window;
struct nsurl;
/* c/lesezeichen.c: Adresse der angezeigten bzw. ladenden Seite, sonst NULL */
struct nsurl *ns_seite_adresse(struct browser_window *bw);

/* c/design.c */
void ns_an_ort_neu(struct gui_window *gw);

/* c/adressfeld.c */
void ns_adresse_anlegen(struct fbtk_widget_s *w);
void ns_adresse_weg(struct fbtk_widget_s *w);
void ns_adresse_setzen(struct fbtk_widget_s *w, const char *adresse);
void ns_adresse_fertig(void);
void ns_adresse_abbrechen(void);
bool ns_adresse_markiert(struct fbtk_widget_s *w);
void ns_adresse_taste(struct fbtk_widget_s *w, bool ersetzt, bool anfang);
void ns_adresse_kopieren(struct gui_window *gw);
/* c/meldung.c */
bool ns_deutsch(void);

/* Schrift: Breite, Stelle, Umbruch (wie fb_font_…) und Zeichnen */
void ns_schrift_start(void);
bool ns_schrift_glatt(void);
nserror ns_schrift_breite(const struct plot_font_style *stil, const char *text, size_t n, int *breite);
nserror ns_schrift_stelle(const struct plot_font_style *stil, const char *text, size_t n, int x, size_t *stelle, int *ist_x);
nserror ns_schrift_umbruch(const struct plot_font_style *stil, const char *text, size_t n, int x, size_t *stelle, int *ist_x);
/* in plot_font_style.flags: Text einer Seite, ns_schrift_zoom-fach */
#define NS_FONTF_ZOOM 64
void ns_schrift_zeichnen(struct nsfb_s *nsfb, const struct plot_font_style *stil, int x, int y, const char *text, size_t n);

/* Bedienelemente */
struct fbtk_widget_s *ns_knopf_anlegen(struct fbtk_widget_s *eltern, int x, int y, int b, int h, enum ns_art art, enum ns_zeichen zeichen,
				       const char *text, unsigned zustand, int (*klick)(struct fbtk_widget_s *, struct fbtk_callback_info *),
				       void *pw, struct gui_window *gw);
void ns_knopf_text(struct fbtk_widget_s *w, const char *text, int t0, int t1);
int ns_grund_malen(struct fbtk_widget_s *w, struct fbtk_callback_info *cbi);
void ns_flaeche_malen(struct fbtk_widget_s *w, enum ns_art art, int zeichen, unsigned zustand, const char *text, int t0, int t1);
int ns_laden_klick(struct fbtk_widget_s *w, struct fbtk_callback_info *cbi);
int ns_menue_klick(struct fbtk_widget_s *w, struct fbtk_callback_info *cbi);

#endif
