/* ESP32-OS, Browser (Y3): abgerundete Ecken (`border-radius`) und Schatten
 * (`box-shadow`).
 *
 * libcss 0.9 (NetSurf 3.11) kennt beide Eigenschaften nicht (am Board in
 * den CSS-Lücken: box-shadow 19, border-radius 9 auf einer Wikipedia-Seite).
 * Eine neue Eigenschaft in libcss hiesse Parser, Bytecode, Kaskade und
 * berechneten Stil in rund 15 Dateien von libcss umzubauen. Stattdessen
 * schreibt c/css_vorbereitung.c die Werte in Eigenschaften, die libcss
 * vollständig rechnet (Einheiten, Kaskade, :hover, @media), NetSurf aber nie
 * liest – die Mehrspalten- und Seitenumbruch-Eigenschaften (NetSurf 3.11
 * kennt kein Mehrspalten-Layout und druckt nicht; vom Autor gesetzte Werte
 * dieser Eigenschaften verwirft die Vorbereitung):
 *
 *   border-radius:  Länge → column-width, Prozent → column-count (1–100),
 *                   welche Ecken: page-break-before (oben: auto = beide,
 *                   left = nur links, right = nur rechts, avoid = keine),
 *                   page-break-after ebenso für unten.
 *   box-shadow:     column-rule-style (none = kein Schatten; dotted/dashed/
 *                   solid/double = Vorzeichen von x/y), column-gap = |x|,
 *                   column-rule-width = |y|, orphans = Unschärfe in px + 1
 *                   (orphans muss positiv sein), dazu 256 · `spread`
 *                   (negativ: 256 · (128 + Betrag)),
 *                   column-rule-color = Farbe.
 *
 * Gezeichnet wird in der Kopie von content/handlers/html/redraw.c, Punkt für
 * Punkt in der Auflösung des Displays: erst der Schatten neben dem Kasten,
 * dann merkt sich ns_ecken_merken(), was hinter seinen Ecken liegt. Nach
 * Hintergrund und Rahmen legt ns_ecken_runden() es mit weicher Kante zurück,
 * nach Bildern und beschnittenem Inhalt noch einmal. Näherung: elliptische
 * Radien (`/`) und verschiedene Radien je Ecke nehmen den grössten; Schatten
 * nur einer je Kasten, nach aussen (`inset` entfällt).
 */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>

#include <libcss/libcss.h>
#include <libnsfb.h>
#include <libnsfb_plot.h>

#include "utils/errors.h"
#include "netsurf/types.h"
#include "netsurf/plotters.h"
#include "netsurf/plot_style.h"
#include "netsurf/css.h"
#include "html/box.h"

#include "nsfb.h"
#include "plot.h"

#include "nativ.h"

/* framebuffer.c-Kopie (build.rs) */
struct nsfb_s *ns_flaeche_jetzt(void);

/* Längen der Vorbereitung in Gerätepunkte (wie redraw.c) */
static int punkte(const css_computed_style *s, const css_unit_ctx *u, css_fixed l, css_unit e, float scale)
{
	int v = FIXTOINT(css_unit_len2device_px(s, u, l, e));
	return (int)(v * scale);
}

/* NetSurf-Farbe (0xAABBGGRR, A = Durchsichtigkeit) mit Deckkraft `a`
 * (0–255) über `hinter` legen */
static colour mischen(colour c, colour hinter, unsigned a)
{
	colour aus = 0;
	int k;
	for (k = 0; k < 24; k += 8) {
		unsigned v = (c >> k) & 255, h = (hinter >> k) & 255;
		aus |= ((v * a + h * (255 - a)) / 255) << k;
	}
	return aus;
}

/* Farbe eines Rands für NetSurf, das keine Deckkraft kennt: gemischt mit der
 * Fläche dahinter (Kopien von redraw.c und redraw_border.c) */
colour ns_rand_hinter;
colour ns_rand_farbe(css_color c)
{
	return mischen(nscss_color_to_ns(c), ns_rand_hinter, c >> 24);
}

/* Fläche `r` in der Farbe `c` füllen, durchscheinend, wo sie es ist
 * (NetSurf malte `rgba(0,0,0,.05)` ganz schwarz) */
nserror ns_flaeche(const struct redraw_context *ctx, const struct rect *r, css_color c)
{
	plot_style_t st = { .fill_type = PLOT_OP_TYPE_SOLID, .fill_colour = nscss_color_to_ns(c) };
	if (c >> 24 == 255)
		return ctx->plot->rectangle(ctx, &st, r);
	if (ctx->plot->flush != NULL)
		ctx->plot->flush(ctx);
	ns_nativ_schleier(ns_flaeche_jetzt(), r->x0, r->y0, r->x1, r->y1, (c & 0xff000000) | (st.fill_colour & 0xffffff));
	return NSERROR_OK;
}

/* Ecken: welche (Bits 1 oben links, 2 oben rechts, 4 unten rechts, 8 unten
 * links) und Radius in Gerätepunkten (auf die halbe kürzere Seite
 * begrenzt); 0 = keine */
#define OL 1
#define OR 2
#define UR 4
#define UL 8
static int ecken(const struct box *box, const css_unit_ctx *u, float scale, int w, int h, unsigned *maske)
{
	const css_computed_style *s = box->style;
	css_fixed l;
	css_unit e;
	int32_t n;
	int rad = 0, kurz = w < h ? w : h;
	if (s == NULL)
		return 0;
	if (css_computed_column_width(s, &l, &e) == CSS_COLUMN_WIDTH_SET)
		rad = punkte(s, u, l, e, scale);
	else if (css_computed_column_count(s, &n) == CSS_COLUMN_COUNT_SET && n > 0)
		rad = (int)((int64_t)n * kurz / 100);
	if (rad > kurz / 2)
		rad = kurz / 2;
	if (rad <= 0)
		return 0;
	*maske = 0;
	switch (css_computed_page_break_before(s)) {
	case CSS_PAGE_BREAK_BEFORE_LEFT: *maske |= OL; break;
	case CSS_PAGE_BREAK_BEFORE_RIGHT: *maske |= OR; break;
	case CSS_PAGE_BREAK_BEFORE_AVOID: break;
	default: *maske |= OL | OR; break;
	}
	switch (css_computed_page_break_after(s)) {
	case CSS_PAGE_BREAK_AFTER_LEFT: *maske |= UL; break;
	case CSS_PAGE_BREAK_AFTER_RIGHT: *maske |= UR; break;
	case CSS_PAGE_BREAK_AFTER_AVOID: break;
	default: *maske |= UL | UR; break;
	}
	return *maske != 0 ? rad : 0;
}

/* Farbe des Rahmens an einer Seite (oben, rechts, unten, links), wo er
 * durchscheint mit der darunter; false: ganz durchsichtig, dort bleibt der
 * Hintergrund */
static bool rand_farbe(const css_computed_style *s, int seite, colour hinter, uint32_t *aus)
{
	css_color c = 0, g = 0;
	switch (seite) {
	case 0: css_computed_border_top_color(s, &c); break;
	case 1: css_computed_border_right_color(s, &c); break;
	case 2: css_computed_border_bottom_color(s, &c); break;
	default: css_computed_border_left_color(s, &c); break;
	}
	css_computed_background_color(s, &g);
	*aus = mischen(nscss_color_to_ns(c), g >> 24 == 255 ? nscss_color_to_ns(g) : hinter, c >> 24) & 0xffffff;
	return c >> 24 != 0;
}

/* K261: Wo in einer Zeile die Schrift steht. NetSurf setzte sie immer auf drei
 * Viertel der Höhe: In einem 60 Punkte hohen Menü sass sie 9 Punkte zu tief,
 * in einer Überschrift mit `line-height: 1` fehlte oben ein Stück. Richtig
 * ist die Mitte der Zeile auf der Mitte der Schrift (Ober- und Unterlänge der
 * Inter: 0.969 und 0.241 der Schriftgrösse). */
static float grundlinie(float em, float hoehe)
{
	return hoehe * .5f + em * .364f;
}

float ns_grundlinie(const plot_font_style_t *f, int hoehe);
float ns_grundlinie(const plot_font_style_t *f, int hoehe)
{
	return grundlinie(FIXTOFLT(nscss_screen_dpi) / 72 * f->size / PLOT_STYLE_SCALE, hoehe);
}

/* Schriftgrösse in Punkten der Seite; 0: nur aus dem Fenster zu errechnen */
static float em_von(const css_computed_style *s)
{
	css_fixed l = 0;
	css_unit e = CSS_UNIT_PX;
	if (s == NULL)
		return 0;
	css_computed_font_size(s, &l, &e);
	return e == CSS_UNIT_PX || e == CSS_UNIT_PT ? FIXTOFLT(l) * FIXTOFLT(nscss_screen_dpi) / (e == CSS_UNIT_PX ? 96 : 72) : 0;
}

float ns_grundlinie_stil(const css_computed_style *s, int hoehe);
float ns_grundlinie_stil(const css_computed_style *s, int hoehe)
{
	const float em = em_von(s);
	return em > 0 ? grundlinie(em, hoehe) : hoehe * .75f;
}

/* Strich unter (NetSurf: 0.9 der Höhe), über oder durch den Text */
float ns_strich(const struct box *b, float anteil);
float ns_strich(const struct box *b, float anteil)
{
	const float em = b->type == BOX_TEXT ? em_von(b->style) : 0;
	return em > 0 ? grundlinie(em, b->height) + em * (anteil > .8f ? .16f : anteil < .2f ? -.95f : -.27f) : b->height * anteil;
}

/* Gemeinsame Grundlinie der Boxen von `d` bis vor `ende` in einer Zeile;
 * -1: Ein Bild oder Kasten macht sie so hoch. `zeile`: Stil des Absatzes */
float ns_zeile_grund(const struct box *d, const struct box *ende, const css_computed_style *zeile, int hoch);
float ns_zeile_grund(const struct box *d, const struct box *ende, const css_computed_style *zeile, int hoch)
{
	float g = -1;
	bool kasten = false;
	for (; d != ende; d = d->next) {
		if (d->type == BOX_TEXT && d->height == hoch)
			g = fmaxf(g, ns_grundlinie_stil(d->style, hoch));
		else if (d->type == BOX_INLINE_BLOCK || (d->type == BOX_INLINE && d->inline_end == NULL))
			kasten = kasten || d->margin[TOP] + d->border[TOP].width + d->padding[TOP] + d->height + d->padding[BOTTOM] +
						   d->border[BOTTOM].width + d->margin[BOTTOM] >= hoch;
	}
	return g < 0 && !kasten ? ns_grundlinie_stil(zeile, hoch) : g;
}

/* So viel tiefer als der Anfang der Zeile sitzt die Box */
int ns_zeile_versatz(const struct box *d, float grund, int hoch);
int ns_zeile_versatz(const struct box *d, float grund, int hoch)
{
	const float v = grund < 0 ? (hoch - d->height) * .75f : grund - ns_grundlinie_stil(d->style, d->height);
	return v > 0 ? (int)(v + (grund < 0 ? 0 : .5f)) : 0;
}

/* H6: So weit ragt etwas höchstens über die Box hinaus (Gerätepunkte): bei
 * Text die Schrift in einer engen Zeile, sonst ein Schatten üblicher
 * Grösse. */
int ns_ecken_ueberstand(const struct box *box, const css_unit_ctx *u, float scale)
{
	css_fixed l = 0;
	css_unit e = CSS_UNIT_PX;
	int px;
	if (box->type != BOX_TEXT || box->style == NULL)
		return (int)(100 * scale);
	css_computed_font_size(box->style, &l, &e);
	px = FIXTOINT(css_unit_len2device_px(box->style, u, l, e));
	/* (kleinste Schrift: font_min_size) */
	px = (px > 12 ? px : 12) - (int)ns_grundlinie_stil(box->style, box->height);
	return (int)((px > 0 ? px : 0) * scale) + 1;
}

/* ------------------------------------------------ Punkt für Punkt malen */

/* Ein Punkt der Fläche als 0xBBGGRR */
static inline uint32_t punkt_lesen(const nsfb_t *f, int x, int y)
{
	const uint8_t *z = f->ptr + (ptrdiff_t)y * f->linelen;
	uint32_t p;
	if (f->bpp == 16) {
		p = ((const uint16_t *)(const void *)z)[x];
		return (p >> 11) * 255 / 31 | (p >> 5 & 63) * 255 / 63 << 8 | (p & 31) * 255 / 31 << 16;
	}
	p = ((const uint32_t *)(const void *)z)[x];
	return p >> 16 & 0xff | (p & 0xff00) | (p & 0xff) << 16;
}

/* Das Raster haftet an der Seite: Sonst passte beim Rollen das Verschobene
 * nicht zum neu Gezeichneten. */
static int raster_x, raster_y;

/* `c` (0xBBGGRR) mit der Deckkraft `a` (0–255) über den Punkt legen. Bei 16
 * Bit gerastert, sonst zeigt ein sanfter Schatten Stufen. */
static inline void punkt_mischen(const nsfb_t *f, int x, int y, uint32_t c, uint32_t a)
{
	static const uint8_t RASTER[4][4] = { { 1, 17, 5, 21 }, { 25, 9, 29, 13 }, { 7, 23, 3, 19 }, { 31, 15, 27, 11 } };
	uint8_t *z = f->ptr + (ptrdiff_t)y * f->linelen;
	const uint32_t p = punkt_lesen(f, x, y), b = 255 - a;
	const uint32_t r = (p & 0xff) * b + (c & 0xff) * a, g = (p >> 8 & 0xff) * b + (c >> 8 & 0xff) * a,
		       u = (p >> 16 & 0xff) * b + (c >> 16 & 0xff) * a;
	if (f->bpp == 16) {
		const uint32_t d = a == 255 ? 65025 / 2 : RASTER[(y + raster_y) & 3][(x + raster_x) & 3] * (65025u / 32);
		((uint16_t *)(void *)z)[x] = (uint16_t)((r * 31 + d) / 65025 << 11 | (g * 63 + d) / 65025 << 5 | (u * 31 + d) / 65025);
	} else {
		uint32_t *q = (uint32_t *)(void *)z + x;
		*q = (*q & 0xff000000u) | (r + 127) / 255 << 16 | (g + 127) / 255 << 8 | (u + 127) / 255;
	}
}

/* Direkt auf die Fläche malen, in deren eigenen Punkten und innerhalb von
 * `wo` und dem Ausschnitt. Bisher Gesammeltes kommt zuerst dran. */
static void direkt(const struct redraw_context *ctx, nsfb_bbox_t wo, void (*f)(nsfb_t *nsfb, void *pw), void *pw)
{
	nsfb_t *nsfb = ns_flaeche_jetzt();
	if (ctx->plot->flush != NULL)
		ctx->plot->flush(ctx);
	ns_nativ_in_seite(&raster_x, &raster_y);
	if (ns_nativ_ist(nsfb)) {
		ns_nativ_malen(nsfb, wo, f, pw);
	} else {
		nsfb_bbox_t clip = nsfb->clip;
		wo.x0 = wo.x0 > clip.x0 ? wo.x0 : clip.x0;
		wo.y0 = wo.y0 > clip.y0 ? wo.y0 : clip.y0;
		wo.x1 = wo.x1 < clip.x1 ? wo.x1 : clip.x1;
		wo.y1 = wo.y1 < clip.y1 ? wo.y1 : clip.y1;
		if (wo.x0 >= wo.x1 || wo.y0 >= wo.y1 || nsfb->ptr == NULL)
			return;
		nsfb->clip = wo;
		f(nsfb, pw);
		nsfb->clip = clip;
	}
}

/* Kasten in Punkten der Fläche */
static nsfb_bbox_t in_punkten(int x0, int y0, int x1, int y1, int *m)
{
	nsfb_bbox_t k = { x0, y0, x1, y1 };
	*m = ns_nativ_mass(ns_flaeche_jetzt());
	if (*m != 4) {
		k.x0 = ns_nativ_x(x0);
		k.y0 = ns_nativ_y(y0);
		k.x1 = ns_nativ_x(x1);
		k.y1 = ns_nativ_y(y1);
	}
	return k;
}

/* ------------------------------------------------------------- Ecken */

/* Eine Ecke mit dem Radius `rad`: So viele Punkte der Zeile `j` (0 = am Rand)
 * liegen nicht ganz im Bogen. */
static int neben_bogen(int rad, int j)
{
	const float innen = (float)rad - .5f, dy = innen - (float)j, t = innen * innen - dy * dy;
	const int n = t > 0 ? (int)ceilf(innen - sqrtf(t)) : rad;
	return n < 0 ? 0 : n > rad ? rad : n;
}

/* Was hinter den Ecken eines Kastens lag, bevor er gezeichnet wurde */
struct ns_ecken {
	struct ns_ecken *vor;
	const struct box *box;
	nsfb_bbox_t k;
	int rad, je; /* Punkte je Ecke */
	unsigned maske;
	colour hinter;
	bool holen; /* sonst zurücklegen */
	/* Rahmen: Breiten oben, rechts, unten, links; Farbe je Ecke */
	int rand[4];
	uint32_t farbe[4];
	bool malen[4];
	uint32_t *px; /* NULL: Der Speicher reichte nicht, dort lag `hinter` */
};

/* Höchstens so viele Punkte merken, je Radius (rund ein Fünftel seines
 * Quadrats) und zusammen; sonst gilt die Farbe dahinter. Der Radius zuerst:
 * Die Summe läuft bei riesigen Kästen über. */
#define RADIUS_MAX 300
#define ECKEN_MAX (64 * 1024)

static inline float klemmen(float f)
{
	return f < 0 ? 0 : f > 1 ? 1 : f;
}

static void f_ecken(nsfb_t *nsfb, void *pw)
{
	const struct ns_ecken *e = pw;
	const nsfb_bbox_t c = nsfb->clip;
	const float rad = (float)e->rad;
	for (int q = 0; q < 4; q++) {
		const bool rechts = q == 1 || q == 2, unten = q >= 2;
		const int breit = e->rand[rechts ? 1 : 3], hoch = e->rand[unten ? 2 : 0];
		const float a = rad - (float)breit, b = rad - (float)hoch;
		const bool rand = !e->holen && e->malen[q] && (breit > 0 || hoch > 0);
		uint32_t *px = e->px != NULL ? e->px + q * e->je : NULL;
		if (!(e->maske & 1u << q))
			continue;
		for (int j = 0; j < e->rad; j++) {
			const int y = unten ? e->k.y1 - 1 - j : e->k.y0 + j;
			const bool sichtbar = y >= c.y0 && y < c.y1;
			const int n = sichtbar || px != NULL ? neben_bogen(e->rad, j) : 0;
			const float dy = rad - .5f - (float)j;
			if (sichtbar) {
				/* (nur was im Ausschnitt liegt) */
				const int von = rechts ? e->k.x1 - c.x1 : c.x0 - e->k.x0, bis = rechts ? e->k.x1 - c.x0 : c.x1 - e->k.x0;
				const int ende = rand ? e->rad : n;
				for (int i = von > 0 ? von : 0; i < (bis < ende ? bis : ende); i++) {
					const int x = rechts ? e->k.x1 - 1 - i : e->k.x0 + i;
					const float dx = rad - .5f - (float)i;
					if (e->holen) {
						px[i] = punkt_lesen(nsfb, x, y);
						continue;
					}
					if (rand) {
						/* neben dem inneren Bogen (eine Ellipse, wenn die
						 * Seiten verschieden breit sind) */
						float innen = 0;
						if (a > 0 && b > 0) {
							const float u = dx / a, v = dy / b;
							innen = klemmen((1 - sqrtf(u * u + v * v)) * (a + b) / 2 + .5f);
						}
						if (innen >= 1 && i >= n)
							break;
						if (innen < 1)
							punkt_mischen(nsfb, x, y, e->farbe[q], (uint32_t)((1 - innen) * 255 + .5f));
					}
					if (i < n) {
						const float aussen = klemmen(sqrtf(dx * dx + dy * dy) - rad + .5f);
						if (aussen > 0)
							punkt_mischen(nsfb, x, y, px != NULL ? px[i] : e->hinter & 0xffffff, (uint32_t)(aussen * 255 + .5f));
					}
				}
			}
			if (px != NULL)
				px += n;
		}
	}
}

/* Vor dem Hintergrund des Kastens (Randkante x0..x1, y0..y1): merken, was
 * hinter seinen runden Ecken liegt; NULL: Er hat keine. Gehört danach
 * ns_ecken_weg(). */
struct ns_ecken *ns_ecken_merken(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale,
				 int x0, int y0, int x1, int y1, colour hinter)
{
	unsigned maske = 0;
	int rad = ecken(box, u, scale, x1 - x0, y1 - y0, &maske), m;
	struct ns_ecken *e = rad > 0 ? calloc(1, sizeof *e) : NULL;
	if (e == NULL)
		return NULL;
	e->box = box;
	e->k = in_punkten(x0, y0, x1, y1, &m);
	e->rad = rad * m / 4;
	e->maske = maske;
	e->hinter = hinter;
	for (int j = 0; e->rad <= RADIUS_MAX && j < e->rad; j++)
		e->je += neben_bogen(e->rad, j);
	if (e->je > 0 && 4 * e->je <= ECKEN_MAX)
		e->px = malloc(4 * (size_t)e->je * sizeof *e->px);
	if (e->px != NULL) {
		for (int i = 0; i < 4 * e->je; i++)
			e->px[i] = hinter & 0xffffff;
		e->holen = true;
		direkt(ctx, e->k, f_ecken, e);
		e->holen = false;
	}
	return e;
}

void ns_ecken_weg(struct ns_ecken **e)
{
	if (*e != NULL)
		free((*e)->px);
	free(*e);
	*e = NULL;
}

/* Nach Hintergrund, Rahmen (Breiten in Gerätepunkten) und Inhalt: Der Rahmen
 * folgt dem Bogen, und daneben steht wieder, was vorher da war. */
void ns_ecken_runden(const struct redraw_context *ctx, struct ns_ecken *e, int bo, int br, int bu, int bl)
{
	int m;
	if (e == NULL)
		return;
	/* (hat ein Kasten nur links einen Balken, gilt dessen Farbe) */
	for (int q = 0; q < 4; q++)
		e->malen[q] = rand_farbe(e->box->style, (q < 2 ? bo : bu) > 0 ? (q < 2 ? 0 : 2) : q == 1 || q == 2 ? 1 : 3, e->hinter, &e->farbe[q]);
	m = ns_nativ_mass(ns_flaeche_jetzt());
	e->rand[0] = bo * m / 4;
	e->rand[1] = br * m / 4;
	e->rand[2] = bu * m / 4;
	e->rand[3] = bl * m / 4;
	direkt(ctx, e->k, f_ecken, e);
}

/* ------------------------------------------------------------ Schatten */

struct schatten {
	nsfb_bbox_t k;	  /* der Kasten: darunter ist nichts zu malen */
	nsfb_bbox_t s;	  /* der Schatten ohne Unschärfe */
	int rad, b;	  /* seine Ecken, die Unschärfe */
	unsigned maske;	  /* welche Ecken des Kastens rund sind */
	int eck;	  /* und wie sehr */
	uint32_t farbe;
	uint8_t *kurve;	  /* Deckkraft nach Abstand, in Viertelpunkten ab -b - 1 */
	int kurve_n;
};

static void f_schatten(nsfb_t *nsfb, void *pw)
{
	const struct schatten *s = pw;
	const nsfb_bbox_t c = nsfb->clip;
	const float mx = (float)(s->s.x0 + s->s.x1) / 2, my = (float)(s->s.y0 + s->s.y1) / 2;
	const float hw = (float)(s->s.x1 - s->s.x0) / 2 - (float)s->rad, hh = (float)(s->s.y1 - s->s.y0) / 2 - (float)s->rad;
	for (int y = c.y0; y < c.y1; y++) {
		const float qy = fabsf((float)y + .5f - my) - hh;
		int von = c.x1, bis = c.x1;
		if (y >= s->k.y0 && y < s->k.y1) {
			/* Punkte, die der Kasten ganz deckt, bleiben aus */
			const int o = y - s->k.y0, u = s->k.y1 - 1 - y;
			von = s->k.x0;
			bis = s->k.x1;
			if (o < s->eck) {
				von += s->maske & OL ? neben_bogen(s->eck, o) : 0;
				bis -= s->maske & OR ? neben_bogen(s->eck, o) : 0;
			} else if (u < s->eck) {
				von += s->maske & UL ? neben_bogen(s->eck, u) : 0;
				bis -= s->maske & UR ? neben_bogen(s->eck, u) : 0;
			}
		}
		for (int x = c.x0; x < c.x1; x++) {
			float qx, d;
			int i;
			if (x >= von && x < bis) {
				x = bis - 1;
				continue;
			}
			qx = fabsf((float)x + .5f - mx) - hw;
			d = qx > 0 && qy > 0 ? sqrtf(qx * qx + qy * qy) : qx > qy ? qx : qy;
			i = (int)((d - (float)s->rad + (float)s->b + 1) * 4);
			i = i < 0 ? 0 : i;
			if (i < s->kurve_n && s->kurve[i] != 0)
				punkt_mischen(nsfb, x, y, s->farbe, s->kurve[i]);
		}
	}
}

/* So viel deckt ein Schatten mit der Unschärfe `b` im Abstand `d` von seinem
 * Rand (innen negativ): fast die Glockenkurve */
static float verlauf(float d, float b)
{
	const float t = b < 1 ? klemmen(.5f - d) : klemmen((b - d) / (2 * b));
	return t * t * (3 - 2 * t);
}

/* Schatten der Box (Randkante x0..x1, y0..y1) neben ihr zeichnen, in `clip`
 * (dem ganzen Neuzeichenbereich); danach gilt wieder `r`. */
void ns_ecken_schatten(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale,
		       int x0, int y0, int x1, int y1, const struct rect *clip, const struct rect *r)
{
	const css_computed_style *s = box->style;
	struct schatten a = { .maske = OL | OR | UR | UL };
	css_fixed l;
	css_unit e;
	css_color farbe = 0xff000000;
	int32_t unschaerfe = 0;
	int sx = 0, sy = 0, mehr, m, kurz;
	uint8_t art;
	float voll;
	nsfb_bbox_t wo;
	if (s == NULL)
		return;
	art = css_computed_column_rule_style(s);
	if (art != CSS_COLUMN_RULE_STYLE_DOTTED && art != CSS_COLUMN_RULE_STYLE_DASHED &&
	    art != CSS_COLUMN_RULE_STYLE_SOLID && art != CSS_COLUMN_RULE_STYLE_DOUBLE)
		return;
	if (css_computed_column_gap(s, &l, &e) == CSS_COLUMN_GAP_SET)
		sx = punkte(s, u, l, e, scale);
	if (css_computed_column_rule_width(s, &l, &e) == CSS_COLUMN_RULE_WIDTH_WIDTH)
		sy = punkte(s, u, l, e, scale);
	if (art == CSS_COLUMN_RULE_STYLE_DASHED || art == CSS_COLUMN_RULE_STYLE_DOUBLE)
		sx = -sx;
	if (art == CSS_COLUMN_RULE_STYLE_SOLID || art == CSS_COLUMN_RULE_STYLE_DOUBLE)
		sy = -sy;
	if (css_computed_orphans(s, &unschaerfe) != CSS_ORPHANS_SET || unschaerfe < 1)
		unschaerfe = 1;
	unschaerfe -= 1;
	mehr = unschaerfe >> 8 & 0xff;
	mehr = mehr > 128 ? 128 - mehr : mehr;
	unschaerfe &= 0xff;
	/* Grenzen gegen riesige Werte (Zeichenaufwand, Überlauf):
	 * Unschärfe 200, Versatz 2000 Punkte */
	if (unschaerfe > 200)
		unschaerfe = 200;
	if (sx > 2000 || sx < -2000)
		sx = sx > 0 ? 2000 : -2000;
	if (sy > 2000 || sy < -2000)
		sy = sy > 0 ? 2000 : -2000;
	if (css_computed_column_rule_color(s, &farbe) != CSS_COLUMN_RULE_COLOR_COLOR)
		css_computed_color(s, &farbe);
	if (farbe >> 24 == 0 || (unschaerfe == 0 && sx == 0 && sy == 0 && mehr <= 0))
		return;
	a.farbe = nscss_color_to_ns(farbe) & 0xffffff;
	a.eck = ecken(box, u, scale, x1 - x0, y1 - y0, &a.maske);
	a.k = in_punkten(x0, y0, x1, y1, &m);
	a.eck = a.eck * m / 4;
	a.b = (int)((float)unschaerfe * scale) * m / 4;
	mehr = (int)((float)mehr * scale) * m / 4;
	a.s.x0 = a.k.x0 + sx * m / 4 - mehr;
	a.s.x1 = a.k.x1 + sx * m / 4 + mehr;
	a.s.y0 = a.k.y0 + sy * m / 4 - mehr;
	a.s.y1 = a.k.y1 + sy * m / 4 + mehr;
	/* Unschärfe rundet auch eckige Kästen */
	a.rad = a.eck > 0 && a.eck + mehr > a.b ? a.eck + mehr : a.b;
	kurz = a.s.x1 - a.s.x0 < a.s.y1 - a.s.y0 ? a.s.x1 - a.s.x0 : a.s.y1 - a.s.y0;
	a.rad = a.rad > kurz / 2 ? kurz / 2 : a.rad;
	/* Ist der Kasten schmaler als die Unschärfe, wird der Schatten nirgends
	 * ganz dunkel */
	voll = (float)(farbe >> 24);
	voll *= 2 * verlauf((float)(a.s.x0 - a.s.x1) / 2, (float)a.b) - 1;
	voll *= 2 * verlauf((float)(a.s.y0 - a.s.y1) / 2, (float)a.b) - 1;
	a.kurve_n = (2 * a.b + 3) * 4;
	a.kurve = malloc((size_t)a.kurve_n);
	if (a.kurve == NULL || kurz <= 0) {
		free(a.kurve);
		return;
	}
	for (int i = 0; i < a.kurve_n; i++)
		a.kurve[i] = (uint8_t)(voll * verlauf(((float)i + .5f) / 4 - (float)a.b - 1, (float)a.b) + .5f);
	wo = (nsfb_bbox_t){ a.s.x0 - a.b - 1, a.s.y0 - a.b - 1, a.s.x1 + a.b + 1, a.s.y1 + a.b + 1 };
	if (ctx->plot->clip(ctx, clip) == NSERROR_OK) {
		direkt(ctx, wo, f_schatten, &a);
		ctx->plot->clip(ctx, r);
	}
	free(a.kurve);
}
