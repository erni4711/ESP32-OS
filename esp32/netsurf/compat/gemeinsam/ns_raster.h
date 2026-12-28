/* ESP32-OS, Browser: Abstände und Raster im Flex-Layout (raster.c) */
#ifndef NS_RASTER_H
#define NS_RASTER_H

#include <stdbool.h>
#include <stddef.h>

struct box;

/* „50% - 8px“ als eine Prozentzahl (css_vorbereitung.c, prozent_punkte()):
 * Bits 17–30 Viertelpunkte + 8192, Bits 0–16 256stel-Prozent + 65536. Echte
 * Prozente bleiben unter NS_GEMISCHT. Hier: davon `a` bei der Breite `b`, mit
 * oder ohne die Punkte. */
#define NS_GEMISCHT (192 << 17) /* 24576 % */
int ns_prozent(css_fixed a, int b, bool punkte);

/* K262: `width: fit-content`, `max-content`, `min-content` stehen als 2000001
 * bis 2000003 Punkte im Stil (css_vorbereitung.c): 1, 2, 3; sonst 0. Für alle,
 * die nur nach der Breite fragen, ist das `auto`. */
static inline int ns_breite_art(const css_computed_style *s)
{
	css_fixed v = 0;
	css_unit u = CSS_UNIT_PX;
	return s != NULL && css_computed_width(s, &v, &u) == CSS_WIDTH_SET && u == CSS_UNIT_PX && v > INTTOFIX(2000000) ? FIXTOINT(v) - 2000000 : 0;
}

static inline uint8_t ns_breite(const css_computed_style *s, css_fixed *v, css_unit *u)
{
	return ns_breite_art(s) != 0 ? CSS_WIDTH_AUTO : css_computed_width(s, v, u);
}
#define css_computed_width(s, v, u) ns_breite(s, v, u)

/* Lage eines Kinds im Raster: Zeile, Anfang und Breite in Punkten */
struct ns_zelle {
	int zeile, hoch; /* erste Zeile (ab 0), wie viele */
	int x, breite;
};

/* `display: grid`? */
bool ns_ist_raster(const struct box *b);
/* Legt der Flex-Kasten seine Kinder nebeneinander (Breite = Summe)? */
bool ns_nebeneinander(const struct box *b);
/* `gap` zwischen Spalten bzw. Zeilen */
int ns_abstand(const struct box *flex, const css_unit_ctx *u, bool zeilen);
/* `aspect-ratio`: Höhe bei Breite 1000; 0: keines, oder die Höhe steht fest */
int ns_verhaeltnis_zahl(const struct box *b);
/* `aspect-ratio`: Höhe des Kastens zu seiner Breite; ohne oder bei höherem
 * Inhalt `hoehe` */
int ns_verhaeltnis(const struct box *b, int hoehe);
/* Schmalste Breite, auf die ein Kind schrumpfen darf */
int ns_inhalt_min(const struct box *b);
/* Rasterlage aller Kinder (`z`: Platz für jedes) */
int ns_raster(const struct box *flex, const css_unit_ctx *u, int breite, struct ns_zelle *z);
int ns_zeile_fr(const struct box *flex, int ab, int hoch);
/* Rückt das Raster seine Kinder in die Mitte ihrer Zelle? */
bool ns_raster_mitte(const struct box *flex);
/* `justify-self`: 1 Anfang, 2 Ende, 3 Mitte, 4 ganze Breite, 0 wie das Raster */
int ns_raster_selbst(const struct box *b);
/* Die Seite wird neu ausgelegt: Gemerktes gilt nicht mehr (layout_flex.c) */
void ns_flex_neuer_gang(void);

#endif
