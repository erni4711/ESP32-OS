/* ESP32-OS, Browser: Abstände und Raster im Flex-Layout (raster.c) */
#ifndef NS_RASTER_H
#define NS_RASTER_H

#include <stdbool.h>
#include <stddef.h>

struct box;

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
/* Rückt das Raster seine Kinder in die Mitte ihrer Zelle? */
bool ns_raster_mitte(const struct box *flex);
/* `justify-self`: 1 Anfang, 2 Ende, 3 Mitte, 4 ganze Breite, 0 wie das Raster */
int ns_raster_selbst(const struct box *b);
/* Die Seite wird neu ausgelegt: Gemerktes gilt nicht mehr (layout_flex.c) */
void ns_flex_neuer_gang(void);

#endif
