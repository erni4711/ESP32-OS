/* ESP32-OS (H4): Der Browser zeichnet in echten Displaypunkten (c/nativ.c).
 *
 * NetSurf, fbtk und alle Eingaben rechnen in logischen Punkten (ein
 * CSS-Punkt = ein logischer Punkt). Erst die Zeichenfunktionen der Fläche
 * übersetzen, nach derselben Regel wie der Kern (kern/src/mass.rs): eine
 * Kante bei x liegt auf floor(x · Massstab), gerechnet ab dem Rand des
 * Fensters. Bei Massstab 1 gelten die Funktionen von libnsfb.
 *
 * Eine eigene Kopie des Bilds hat der Browser nicht: Die Fläche leiht für
 * jeden Zeichenschritt das Bild des Fensters (struct ns_ziel). */
#ifndef NS_NATIV_H
#define NS_NATIV_H
#include <stdbool.h>
#include <stdint.h>

struct nsfb_s;
struct nsfb_bbox_s;

/* Geliehenes Bild (wie in src/aussehen.rs), Gerätepunkte ab der linken
 * oberen Ecke der Fläche */
struct ns_ziel {
	uint16_t *px;
	int32_t zeile;		/* Byte je Zeile */
	int32_t mass;		/* Massstab in Vierteln */
	int32_t ox, oy;		/* Lage der Fläche im Fenster (logisch) */
	int32_t x0, y0, x1, y1; /* sichtbar; zurück: was bemalt wurde */
};

typedef void (*ns_zug_fn)(void *pw, struct ns_ziel *ziel);
/* Leiht das Bild und ruft `f` damit auf; `f` NULL: das Zeichnen beginnt */
typedef void (*ns_leihen_fn)(ns_zug_fn f, void *pw);

/* Fläche der Anzeige anmelden (nach select_plotters; NULL: es gibt keine
 * mehr). Mit `fertig` gehört das Bild einem Fenster des Kerns:
 * Bedienelemente malt er selbst hinein, und `fertig` zeigt es an */
void ns_nativ_einrichten(struct nsfb_s *nsfb, ns_leihen_fn leihen, void (*fertig)(void));
/* Ein Durchlauf ist fertig gezeichnet (gui.c-Kopie) */
void ns_bild_fertig(void);

/* Ist das die Fläche der Anzeige (nicht ein Bild im Speicher)? */
bool ns_nativ_ist(const struct nsfb_s *nsfb);
/* Massstab in Vierteln (4 für Bilder im Speicher) */
int ns_nativ_mass(const struct nsfb_s *nsfb);
/* Kern-Fenster? Dann beginnt gleich das Zeichnen */
bool ns_nativ_fenster(const struct nsfb_s *nsfb);
/* Kanten der Fläche in Gerätepunkten */
int ns_nativ_x(int x);
int ns_nativ_y(int y);
/* Gerätepunkt (0, 0) der Fläche, von der Ecke der Seite aus */
void ns_nativ_in_seite(int *x, int *y);
/* `f` zeichnet mit geliehenem Bild; Puffer, Ausschnitt und Zeichenfunktionen
 * von `nsfb` gelten so lange in Gerätepunkten. `wo`: mehr bemalt es nicht */
void ns_nativ_malen(struct nsfb_s *nsfb, struct nsfb_bbox_s wo, void (*f)(struct nsfb_s *nsfb, void *pw), void *pw);

/* Seite in der Fläche ab (x, y), gerollt um (sx, sy): Solange das gilt,
 * hängt die Rundung am Ort in der Seite statt am Ort im Fenster. Rollen ist
 * dann ein reines Verschieben um ganze Gerätepunkte, ohne Nahtstellen.
 * Zurück: so viele Punkte mehr muss jeder Rand neu gezeichnet werden. */
int ns_nativ_seite(struct nsfb_s *nsfb, int x, int y, int b, int h, int sx, int sy);
void ns_nativ_seite_ende(void);
/* Gerollt von (sx, sy) um (px, py): Bild von `q` nach `z` schieben */
void ns_nativ_schieben(struct nsfb_s *nsfb, struct nsfb_bbox_s *q, struct nsfb_bbox_s *z, int sx, int sy, int px, int py);

/* Rechteck in Gerätepunkten (Bogen, c/ecken.c) */
void ns_nativ_rechteck(struct nsfb_s *nsfb, int x0, int y0, int x1, int y1, uint32_t farbe);

/* Farbe mit Deckkraft (oberstes Byte) über das, was schon da ist; logische
 * Punkte */
void ns_nativ_schleier(struct nsfb_s *nsfb, int x0, int y0, int x1, int y1, uint32_t farbe);

/* Zeichen der Pixelschrift (1 Bit je Punkt) in Gerätepunkten ab (x, y) */
void ns_nativ_pixelzeichen(struct nsfb_s *nsfb, int x, int y, int b, int h, const uint8_t *bits, int zeile, int mass, uint32_t farbe);

#endif
