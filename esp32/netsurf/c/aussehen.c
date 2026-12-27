/* ESP32-OS (Z83): Aussehen des Browsers.
 *
 * Schrift: statt der Pixelschrift 8 × 16 des Framebuffer-Frontends die
 * geglättete Schrift des Systems (Inter, für Code JetBrains Mono) in den
 * Grössen 13 bis 34; Kursiv entsteht durch Schrägstellen. Zeichen, die sie
 * nicht hat (z. B. Chinesisch), kommen weiter aus der Pixelschrift. Bei
 * Massstab 1 sind die Zeichen fertige Masken, sonst entstehen sie aus den
 * Umrissen in Gerätepunkten (H4, c/nativ.h).
 *
 * Bedienelemente: Werkzeugleiste (Zurück, Vor, Neu laden/Anhalten, Adresse,
 * Merken, Tabs, Menü), Listen und Bildlaufleisten. Gezeichnet werden sie von
 * src/aussehen.rs mit den Bausteinen der Oberfläche direkt in das Fenster
 * (in den PC-Tests ohne Fenster über einen Puffer).
 *
 * Im Stil „KolibriOS“ bleibt es bei der Pixelschrift. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "utils/nsoption.h"
#include "utils/nsurl.h"
#include "utils/utf8.h"
#include "netsurf/browser_window.h"
#include "netsurf/plot_style.h"

#include <libnsfb.h>
#include <libnsfb_event.h>
#include <libnsfb_plot.h>

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "framebuffer/font.h"
#include "framebuffer/schedule.h"

#include "aussehen.h"
#include "nativ.h"

/* wie src/aussehen.rs */
struct ns_glyphe {
	int vorschub, dx, dy, b, h;
	const uint8_t *px;
};
struct ns_gesetzt {
	int32_t lage; /* Schreibpunkt, 1/64 Gerätepunkte */
	uint32_t zeichen;
	uint8_t kennung;
};
extern bool ns_glyphe_holen(uint8_t kennung, uint32_t c, struct ns_glyphe *aus);
extern bool ns_umriss(void);
extern int32_t ns_umriss_vorschub(uint8_t kennung, uint32_t c);
extern void ns_umriss_zeichen(const struct ns_gesetzt *liste, size_t n, int mass, void (*f)(void *pw, const struct ns_glyphe *g), void *pw);
extern void ns_malen_fenster(int art, int zeichen, uint32_t zustand, const char *text, const int32_t kasten[4], const int32_t sicht[4], int t0, int t1);
extern void ns_malen(int art, int zeichen, uint32_t zustand, const char *text, int x, int y, int w, int h, int t0, int t1, int mass, uint16_t *aus);

/* c/lesezeichen.c, c/ohne_js.c, c/tabs.c */
bool ns_gemerkt(struct browser_window *bw);
bool ns_js_verlauf(struct browser_window *bw, int n, bool gehen); /* c/js_quickjs.c */
void ns_liste_oeffnen(struct browser_window *bw);
void ns_ohne_js_umschalten(struct browser_window *bw);
bool ns_ohne_js_an(struct browser_window *bw);
void ns_startseite(struct browser_window *bw);
void ns_tab_oeffnen(void);
int ns_tab_anzahl(void);
bool ns_deutsch(void);

/* ---------------------------------------------------------------- Schrift */

/* Entscheid beim Start: alle Breiten und das Zeichnen müssen zusammenpassen */
static bool glatt, umriss;

/* Vorschübe der ersten Zeichen je Schrift (0 = noch nicht geholt, sonst
 * Vorschub in 1/64 Punkten + 1): die Breiten werden beim Layout sehr oft
 * gebraucht */
#define VORRAT 0x180
#define KENNUNGEN 24
static uint16_t vorrat[KENNUNGEN][VORRAT];

void ns_schrift_start(void)
{
	glatt = ns_glatt();
	umriss = glatt && ns_umriss();
	memset(vorrat, 0, sizeof vorrat);
}

bool ns_schrift_glatt(void)
{
	return glatt;
}

/* Gewählter Schnitt: Kennung in kern/daten/schrift, Vergrösserung */
struct schnitt {
	uint8_t kennung, mal;
	bool schraeg, doppelt;
	uint8_t px; /* Grösse ohne `mal` */
	/* Ersatz für Zeichen, die der Schrift fehlen: feste Zelle */
	uint8_t ersatz;
};

static struct schnitt waehlen(const plot_font_style_t *stil)
{
	struct schnitt s = { .kennung = 12, .mal = 1, .ersatz = 1 };
	bool fett = stil->weight >= 600;
	/* Punkt mal PLOT_STYLE_SCALE → Bildpunkte bei 90 dpi */
	int px = (int)((int64_t)stil->size * FBTK_DPI / 72 / PLOT_STYLE_SCALE);
	s.schraeg = (stil->flags & (FONTF_ITALIC | FONTF_OBLIQUE)) != 0;
	/* sehr gross (Vergrössern mit zwei Fingern): halbe Grösse, doppelt */
	if (px >= 46) {
		s.mal = 2;
		px /= 2;
	}
	s.px = (uint8_t)(px < 100 ? px : 100);
	if (stil->family == PLOT_FONT_FAMILY_MONOSPACE) {
		s.kennung = px < 23 ? 1 : 2;
		s.ersatz = s.kennung;
		s.doppelt = fett;
		return s;
	}
	if (px < 14)
		s.kennung = fett ? 11 : 10;
	else if (px < 17)
		s.kennung = fett ? 13 : 12;
	else if (px < 21)
		s.kennung = fett ? 14 : 21;
	else if (px < 29)
		s.kennung = fett ? 15 : 22;
	else
		s.kennung = fett ? 23 : 16;
	s.ersatz = px < 23 ? 1 : 2;
	return s;
}

static bool sichtbar(uint32_t c)
{
	/* Trennstelle, Verbinder und Richtungszeichen; Zeichen eigener
	 * Symbolschriften und Emojis hat keine unserer Schriften */
	return c != 0xAD && !(c >= 0x200b && c <= 0x200f) && !(c >= 0x2028 && c <= 0x202e) && !(c >= 0x2060 && c <= 0x206f) && c != 0xFEFF &&
	       !(c >= 0xE000 && c <= 0xF8FF) && !(c >= 0xFE00 && c <= 0xFE0F) && c < 0x1F000;
}

#define STERN(c) ((c) == 0x2605 || (c) == 0x2606)
/* „≡“ und „☰“: das Zeichen vieler Seiten für ihr Menü */
#define MENUE(c) ((c) == 0x2261 || (c) == 0x2630)
/* Zierzeichen (Schneeflocke, Herz, Lupe …). Ein Kästchen an ihrer Stelle
 * sähe nach einem Fehler aus, fehlen sie, merkt es niemand */
#define ZIER(c) (((c) >= 0x2300 && (c) < 0x2400) || ((c) >= 0x25A0 && (c) < 0x27C0) || ((c) >= 0x2B00 && (c) < 0x2C00))

/* Ähnliches Zeichen für eines, das den Schriften fehlt; 0 = keines */
static uint32_t statt(uint32_t c)
{
	if (c >= 0x2460 && c <= 0x2468) /* ① */
		return c - 0x2460 + '1';
	switch (c) {
	case 0x02BC: case 0x2032: return '\'';
	case 0x2033: return '"';
	case 0x2044: case 0x2215: return '/';
	case 0x2012: return 0x2013;
	case 0x2015: return 0x2014;
	case 0x2027: case 0x2219: case 0x25A0: case 0x25A1: case 0x25AA: case 0x25AB: case 0x25CB: case 0x25CF: case 0x25E6: case 0x30FB:
	case 0x2023: case 0x25C9: case 0x25EF:
		return 0x2022;
	case 0x22EE: case 0x22EF: return 0x2026;
	case 0x2139: case 0x24D8: return 'i';
	case 0x25B6: case 0x25B8: case 0x25BA: case 0x276F: case 0x27A4: case 0x25B7: case 0x25B9: case 0x27E9: return 0x203A;
	case 0x25C0: case 0x25C2: case 0x25C4: case 0x276E: case 0x25C1: case 0x25C3: case 0x27E8: return 0x2039;
	case 0x25BC: case 0x25BE: case 0x2304: case 0x25BD: case 0x25BF: case 0x2B07: return 0x2193;
	case 0x25B2: case 0x25B4: case 0x2303: case 0x25B3: case 0x25B5: case 0x2B06: return 0x2191;
	case 0x21D0: case 0x2B05: return 0x2190;
	case 0x2197: case 0x21D2: case 0x2794: case 0x279C: case 0x27F6: case 0x27A1: return 0x2192;
	case 0x2611: case 0x2705: case 0x2713: case 0x2714: return 0x221A;
	case 0x2715: case 0x2716: case 0x2717: case 0x2718: case 0x274C: return 0xD7;
	default: return 0;
	}
}

/* Zeichen in einer Schrift: Vorschub in 1/64 Punkten, < 0 = fehlt */
static int in_schrift(uint8_t kennung, uint32_t c, struct ns_glyphe *g)
{
	if (umriss)
		return ns_umriss_vorschub(kennung, c);
	return ns_glyphe_holen(kennung, c, g) ? g->vorschub * 64 : -1;
}

/* Zeichen holen: Schrift, bei fehlenden Zeichen Ersatz mit fester Zelle
 * (Griechisch, Kyrillisch), dann die grosse fette statt der gewöhnlichen.
 * Zurück: Kennung (0 = keine hat es), `c` danach gezeichnetes Zeichen, `v`
 * Vorschub; `g` nur bei Massstab 1 */
static uint8_t holen(const struct schnitt *s, uint32_t *c, struct ns_glyphe *g, int *v)
{
	const uint8_t wahl[] = { s->kennung, s->kennung == 16 ? 23 : s->ersatz, s->ersatz, 1 };
	if (*c == '\t' || *c == '\n' || *c == '\r' || *c == 0x2009 || *c == 0x202F || *c == 0x3000)
		*c = ' ';
	if (*c == 0x2010 || *c == 0x2011)
		*c = '-';
	for (size_t i = 0; i < sizeof wahl; i++) {
		*v = in_schrift(wahl[i], *c, g);
		if (*v >= 0)
			return wahl[i];
	}
	if (statt(*c) != 0) {
		*c = statt(*c);
		return holen(s, c, g, v);
	}
	return 0;
}

/* Vorschub in 1/64 Punkten */
static int vorschub(const struct schnitt *s, uint32_t c)
{
	struct ns_glyphe g;
	uint32_t z = c;
	uint8_t probe[FB_FONT_HEIGHT];
	int v = 0;
	if (c < VORRAT && s->kennung < KENNUNGEN && vorrat[s->kennung][c] != 0)
		return (vorrat[s->kennung][c] - 1) * s->mal;
	if (sichtbar(c) && holen(s, &z, &g, &v) == 0)
		v = (STERN(c) || MENUE(c) ? s->px : ZIER(z) && !ns_pixel_glyphe(z, false, probe) ? 0 : FB_FONT_WIDTH * (s->ersatz == 2 ? 2 : 1)) * 64;
	if (c < VORRAT && s->kennung < KENNUNGEN && v < 0xFFFF)
		vorrat[s->kennung][c] = (uint16_t)(v + 1);
	return v * s->mal;
}

/* 1/64 Punkte gerundet */
static int ganz(int v)
{
	return (v + 32) >> 6;
}

nserror ns_schrift_breite(const plot_font_style_t *stil, const char *text, size_t n, int *breite)
{
	const struct schnitt s = waehlen(stil);
	size_t i = 0;
	int b = 0;
	while (i < n) {
		/* ASCII ohne Umweg über die UTF-8-Funktionen */
		if ((text[i] & 0x80) == 0) {
			b += vorschub(&s, (uint8_t)text[i]);
			i++;
			continue;
		}
		b += vorschub(&s, utf8_to_ucs4(text + i, n - i));
		i = utf8_next(text, n, i);
	}
	*breite = ganz(b);
	return NSERROR_OK;
}

nserror ns_schrift_stelle(const plot_font_style_t *stil, const char *text, size_t n, int x, size_t *stelle, int *ist_x)
{
	const struct schnitt s = waehlen(stil);
	size_t i = 0;
	int b = 0;
	while (i < n) {
		int v = vorschub(&s, utf8_to_ucs4(text + i, n - i));
		/* näher am Anfang als am Ende dieses Zeichens */
		if (x < ganz(b + v / 2))
			break;
		b += v;
		i = utf8_next(text, n, i);
	}
	*stelle = i;
	*ist_x = ganz(b);
	return NSERROR_OK;
}

nserror ns_schrift_umbruch(const plot_font_style_t *stil, const char *text, size_t n, int x, size_t *stelle, int *ist_x)
{
	const struct schnitt s = waehlen(stil);
	size_t i = 0, leer = 0;
	int b = 0, leer_x = 0;
	while (i < n) {
		if (text[i] == ' ') {
			leer = i;
			leer_x = ganz(b);
		} else if ((uint8_t)text[i] == 0xC2 && (uint8_t)text[i + 1] == 0xAD) {
			/* Trennstelle: hier passt noch ein Strich */
			int mit = ganz(b + vorschub(&s, '-'));
			if (mit <= x || leer == 0) {
				leer = i;
				leer_x = mit;
			}
		}
		b += vorschub(&s, utf8_to_ucs4(text + i, n - i));
		if (ganz(b) > x && leer != 0) {
			/* passt nicht mehr: zurück zum letzten Leerzeichen */
			*ist_x = leer_x;
			*stelle = leer;
			return NSERROR_OK;
		}
		i = utf8_next(text, n, i);
	}
	*ist_x = ganz(b);
	*stelle = i;
	return NSERROR_OK;
}

/* Fläche, in die gezeichnet wird */
struct flaeche {
	nsfb_t *nsfb;
	uint8_t *ptr;
	int zeile;
	bool rgb565;
	nsfb_bbox_t sicht;
};

static bool flaeche_holen(nsfb_t *nsfb, struct flaeche *f)
{
	enum nsfb_format_e format = NSFB_FMT_ANY;
	f->nsfb = nsfb;
	nsfb_get_geometry(nsfb, NULL, NULL, &format);
	f->rgb565 = format == NSFB_FMT_RGB565;
	return nsfb_get_buffer(nsfb, &f->ptr, &f->zeile) == 0 && f->ptr != NULL && nsfb_plot_get_clip(nsfb, &f->sicht);
}

/* Deckung (0–15) am Punkt (u, v) eines Zeichens */
static inline int deckung(const struct ns_glyphe *g, int u, int v)
{
	uint8_t w = g->px[v * ((g->b + 1) / 2) + u / 2];
	return u & 1 ? w >> 4 : w & 15;
}

/* Einen Punkt mit der Deckung `a` (1–15) in der Farbe 0xAABBGGRR mischen */
static inline void punkt(const struct flaeche *f, int zx, int zy, int a, nsfb_colour_t farbe)
{
	const int r = farbe & 0xFF, gr = farbe >> 8 & 0xFF, bl = farbe >> 16 & 0xFF;
	if (!f->rgb565) {
		/* andere Formate (PC-Tests): Punkt mit Deckung */
		uint8_t d = (uint8_t)(a * 17);
		nsfb_bbox_t l = { zx, zy, zx + 1, zy + 1 };
		nsfb_plot_glyph8(f->nsfb, &l, &d, 1, farbe);
	} else {
		uint16_t *p = (uint16_t *)(void *)(f->ptr + (size_t)zy * f->zeile) + zx;
		if (a == 15) {
			*p = (uint16_t)((r & 0xF8) << 8 | (gr & 0xFC) << 3 | bl >> 3);
		} else {
			int pr = *p >> 11, pg = *p >> 5 & 63, pb = *p & 31;
			/* a von 15 → 17 Stufen (0–16), dann schieben */
			int w = a + (a > 7);
			pr += ((r >> 3) - pr) * w / 16;
			pg += ((gr >> 2) - pg) * w / 16;
			pb += ((bl >> 3) - pb) * w / 16;
			*p = (uint16_t)(pr << 11 | pg << 5 | pb);
		}
	}
}

/* Zeichen mit der linken oberen Ecke (x, y), `mal`-fach; `schraeg`: jede
 * Zeile um ein Fünftel ihrer Höhe versetzt */
static void zeichnen(const struct flaeche *f, const struct ns_glyphe *g, int x, int y, int mal, bool schraeg, nsfb_colour_t farbe)
{
	for (int v = 0; v < g->h * mal; v++) {
		int zy = y + v;
		/* Abstand der Zeile von der Grundlinie */
		int dx = schraeg ? -(g->dy * mal + v) / 5 : 0;
		if (zy < f->sicht.y0 || zy >= f->sicht.y1)
			continue;
		for (int u = 0; u < g->b * mal; u++) {
			int zx = x + dx + u;
			int a = deckung(g, u / mal, v / mal);
			if (a != 0 && zx >= f->sicht.x0 && zx < f->sicht.x1)
				punkt(f, zx, zy, a, farbe);
		}
	}
}

struct text {
	const plot_font_style_t *stil;
	struct schnitt s;
	int m; /* Grösse in der Schrift mal Vergrösserung mal Massstab */
	float zoom;
	const char *text;
	size_t n;
	int x, y; /* logisch */
	int mass;
	struct flaeche f;
	int grund, dicker; /* Gerätepunkte: Grundlinie, zweiter Strich */
};

/* Fertiges Zeichen aus den Umrissen: `dx` ab dem Rand der Fläche, `dy` ab
 * der Grundlinie */
static void gesetzt(void *pw, const struct ns_glyphe *g)
{
	const struct text *t = pw;
	const struct flaeche *f = &t->f;
	int y0 = t->grund + g->dy, v0 = f->sicht.y0 - y0, v1 = f->sicht.y1 - y0;
	for (int v = v0 > 0 ? v0 : 0; v < g->h && v < v1; v++) {
		/* schräg: um ein Fünftel der Höhe, zwischen zwei Punkten gemischt */
		int fuenftel = t->s.schraeg ? 1000 - g->dy - v : 1000, misch = fuenftel % 5;
		for (int d = 0; d <= t->dicker; d += t->dicker > 0 ? t->dicker : 1) {
			int x0 = g->dx + d + fuenftel / 5 - 200;
			int u0 = f->sicht.x0 - x0, u1 = f->sicht.x1 - x0;
			int b = g->b + (misch != 0);
			for (int u = u0 > 0 ? u0 : 0; u < b && u < u1; u++) {
				int a = u < g->b ? deckung(g, u, v) : 0;
				if (misch != 0)
					a = (a * (5 - misch) + (u > 0 ? deckung(g, u - 1, v) : 0) * misch + 2) / 5;
				if (a != 0)
					punkt(f, x0 + u, y0 + v, a, t->stil->foreground);
			}
		}
	}
}

/* Stern der Breite `d`, voll oder leer. Eine Stelle liegt darin, wenn sie
 * auf der inneren Seite von mindestens vier seiner fünf Linien liegt. */
static void stern(const struct text *t, int x, int y, int d, bool leer)
{
	static const int16_t linie[5][2] = { { 0, -1024 }, { 974, -316 }, { 602, 828 }, { -602, 828 }, { -974, -316 } };
	const struct flaeche *f = &t->f;
	y -= d * 86 / 100;
	for (int v = 0; v < d; v++)
		for (int u = 0; u < d; u++) {
			int a = 0;
			if (x + u < f->sicht.x0 || x + u >= f->sicht.x1 || y + v < f->sicht.y0 || y + v >= f->sicht.y1)
				continue;
			for (int i = 0; i < 16; i++) {
				int px = 8 * u + 2 * (i & 3) + 1 - 4 * d, py = 8 * v + 2 * (i >> 2) + 1 - 4 * d, aussen = 0, innen = 0;
				for (int k = 0; k < 5; k++) {
					int s = px * linie[k][0] + py * linie[k][1];
					aussen += s <= 1264 * d;
					innen += s <= 580 * d;
				}
				a += aussen >= 4 && !(leer && innen >= 4);
			}
			if (a > 0)
				punkt(f, x + u, y + v, a - (a >> 4), t->stil->foreground);
		}
}

/* Drei Striche in einem Feld der Breite `d` */
static void menue_zeichen(const struct text *t, int x, int y, int d)
{
	const struct flaeche *f = &t->f;
	const int dick = (d + 6) / 12 + (d < 6), rand = d / 8;
	for (int i = 0; i < 3; i++)
		for (int v = y - d / 12 - i * d / 4 - dick, n = 0; n < dick; n++, v++)
			for (int u = x + rand; u < x + d - rand; u++)
				if (u >= f->sicht.x0 && u < f->sicht.x1 && v >= f->sicht.y0 && v < f->sicht.y1)
					punkt(f, u, v, 15, t->stil->foreground);
}

/* Leeres Kästchen für ein Zeichen, das keine Schrift hat (Chinesisch,
 * Arabisch …): dünner Rand mit halber Deckung */
static void kaestchen(const struct text *t, int x, int y, int v)
{
	const struct flaeche *f = &t->f;
	const int d = (t->mass + 2) >> 2, b = (v * t->mass >> 2) - 2 * d, h = t->s.px * t->s.mal * 3 / 4 * t->mass >> 2;
	x += d;
	y -= h;
	for (int j = 0; j < h; j++)
		for (int i = 0; i < b; i++) {
			if (i >= d && i < b - d && j >= d && j < h - d)
				i = b - d;
			if (x + i >= f->sicht.x0 && x + i < f->sicht.x1 && y + j >= f->sicht.y0 && y + j < f->sicht.y1)
				punkt(f, x + i, y + j, 7, t->stil->foreground);
		}
}

/* Zeichen, das der glatten Schrift fehlt: aus der Pixelschrift, sonst ein
 * Kästchen. (x, y): Schreibpunkt auf der Grundlinie in Gerätepunkten, `v`:
 * Vorschub in Punkten */
static void ersatz_zeichen(nsfb_t *nsfb, const struct text *t, int x, int y, uint32_t c, int v)
{
	int m = v / FB_FONT_WIDTH >= 2 ? 2 : 1, h = FB_FONT_HEIGHT * m;
	uint8_t probe[FB_FONT_HEIGHT];
	const uint8_t *bits;
	if (STERN(c)) {
		stern(t, x, y, v * t->mass >> 2, c == 0x2606);
		return;
	}
	if (MENUE(c)) {
		menue_zeichen(t, x, y, v * t->mass >> 2);
		return;
	}
	if (!ns_pixel_glyphe(c, false, probe)) {
		if (!ZIER(c))
			kaestchen(t, x, y, v);
		return;
	}
	bits = fb_get_glyph(c, fb_get_font_style(t->stil), m);
	ns_nativ_pixelzeichen(nsfb, x, y - (h * 3 / 4 * t->mass >> 2), FB_FONT_WIDTH * m, h, bits, FB_FONT_PITCH * m >> 3, t->mass, t->stil->foreground);
}

/* So viele Zeichen gehen zusammen an die Umrisse */
#define GESETZT 32

static void text_umrisse(nsfb_t *nsfb, struct text *t)
{
	struct ns_gesetzt z[GESETZT];
	size_t i = 0, k = 0;
	const int m = t->m, rand = 40 * m / 4;
	const bool fern = t->mass != 4;
	const int x = fern ? ns_nativ_x(t->x) : t->x;
	int stift = 0;
	t->grund = fern ? ns_nativ_y(t->y) : t->y;
	t->dicker = t->s.doppelt ? (t->mass + 2) >> 2 : 0;
	if (x < -(1 << 24) || x >= t->f.sicht.x1)
		return;
	while (i < t->n) {
		uint32_t c = utf8_to_ucs4(t->text + i, t->n - i);
		int v = (int)(vorschub(&t->s, c) * t->zoom), lage = x * 64 + ((stift * t->mass + 2) >> 2), w;
		uint8_t kennung;
		if (lage >> 6 >= t->f.sicht.x1 + rand)
			break;
		i = utf8_next(t->text, t->n, i);
		stift += v;
		if (!sichtbar(c) || (lage >> 6) + (v * t->mass >> 8) + rand < t->f.sicht.x0)
			continue;
		kennung = holen(&t->s, &c, NULL, &w);
		if (kennung == 0) {
			ersatz_zeichen(nsfb, t, lage >> 6, t->grund, c, ganz(v));
			continue;
		}
		z[k++] = (struct ns_gesetzt){ lage, c, kennung };
		if (k == GESETZT) {
			ns_umriss_zeichen(z, k, m, gesetzt, t);
			k = 0;
		}
	}
	if (k > 0)
		ns_umriss_zeichen(z, k, m, gesetzt, t);
}

static void text_masken(nsfb_t *nsfb, struct text *t)
{
	const struct schnitt *s = &t->s;
	const struct flaeche *f = &t->f;
	int x = t->x, y = t->y;
	size_t i = 0;
	while (i < t->n && x < f->sicht.x1) {
		uint32_t c = utf8_to_ucs4(t->text + i, t->n - i);
		int v = ganz(vorschub(s, c)), w;
		struct ns_glyphe g;
		i = utf8_next(t->text, t->n, i);
		if (!sichtbar(c))
			continue;
		if (x + v + 40 >= f->sicht.x0) {
			if (holen(s, &c, &g, &w) != 0) {
				if (g.b > 0) {
					zeichnen(f, &g, x + g.dx * s->mal, y + g.dy * s->mal, s->mal, s->schraeg, t->stil->foreground);
					if (s->doppelt)
						zeichnen(f, &g, x + g.dx * s->mal + 1, y + g.dy * s->mal, s->mal, s->schraeg, t->stil->foreground);
				}
			} else {
				ersatz_zeichen(nsfb, t, x, y, c, v);
			}
		}
		x += v;
	}
}

static void text_malen(nsfb_t *nsfb, void *pw)
{
	struct text *t = pw;
	if (!flaeche_holen(nsfb, &t->f))
		return;
	(umriss ? text_umrisse : text_masken)(nsfb, t);
}

/* Vergrösserte Seite: Umbrochen ist sie in der Grösse davor, und waehlen()
 * kennt nur wenige Grössen – Wörter klebten aneinander oder klafften. Darum
 * wächst hier der Umriss von davor (text_redraw in build.rs). */
float ns_schrift_zoom = 1;

/* Text mit der Grundlinie bei `y` */
void ns_schrift_zeichnen(nsfb_t *nsfb, const plot_font_style_t *stil, int x, int y, const char *text, size_t n)
{
	struct text t = { .stil = stil, .s = waehlen(stil), .text = text, .n = n, .x = x, .y = y, .mass = ns_nativ_mass(nsfb) };
	plot_font_style_t vor = *stil;
	t.zoom = 1;
	if (umriss && stil->flags & NS_FONTF_ZOOM) {
		t.zoom = ns_schrift_zoom;
		vor.size = (plot_style_fixed)(vor.size / t.zoom + .5f);
		t.s = waehlen(&vor);
	}
	t.m = (int)(t.mass * t.s.mal * t.zoom + .5f);
	/* grösser als 64 Punkte wird kein Zeichen (Ablage der Umrisse) */
	if (t.zoom > 1 && t.m * t.s.px > 64 * t.mass) {
		t.m = 64 * t.mass / t.s.px;
		t.zoom = (float)t.m / (t.mass * t.s.mal);
	}
	if (ns_nativ_ist(nsfb)) {
		/* höchstens: Zeichen bis 34 Punkte hoch, doppelt 68 */
		const int hoch = 36 * t.m / t.mass + 1;
		nsfb_bbox_t wo;
		int b;
		ns_schrift_breite(&vor, text, n, &b);
		b = (int)(b * t.zoom);
		wo.x0 = ns_nativ_x(x - hoch / 2);
		wo.y0 = ns_nativ_y(y - hoch);
		wo.x1 = ns_nativ_x(x + b + hoch);
		wo.y1 = ns_nativ_y(y + hoch / 2);
		ns_nativ_malen(nsfb, wo, text_malen, &t);
	} else {
		text_malen(nsfb, &t);
	}
	/* an einer Trennstelle umbrochen */
	if (n > 0 && (uint8_t)text[n] == 0xC2 && (uint8_t)text[n + 1] == 0xAD) {
		int b;
		ns_schrift_breite(&vor, text, n, &b);
		ns_schrift_zeichnen(nsfb, stil, x + (int)(b * t.zoom), y, "-", 1);
	}
}

/* content/handlers/css/dump.c fällt weg (21 KB, nur zur Fehlersuche);
 * box_inspect.c ruft diese Ausgabe auf */
struct css_computed_style;
void nscss_dump_computed_style(FILE *stream, const struct css_computed_style *style);
void nscss_dump_computed_style(FILE *stream, const struct css_computed_style *style)
{
	(void)stream;
	(void)style;
}

/* --------------------------------------------------------- Bedienelemente */

/* Fertiges Element an seine Stelle setzen (nur ohne Fenster, PC-Tests) */
struct teil {
	nsfb_bbox_t l; /* wie die Fläche: Punkte, mit c/nativ.c Gerätepunkte */
	const uint16_t *px;
};

static void teil_setzen(nsfb_t *nsfb, void *pw)
{
	const struct teil *t = pw;
	const nsfb_bbox_t l = t->l;
	struct flaeche f;
	int x0, y0, x1, y1;
	if (!flaeche_holen(nsfb, &f))
		return;
	x0 = l.x0 > f.sicht.x0 ? l.x0 : f.sicht.x0;
	x1 = l.x1 < f.sicht.x1 ? l.x1 : f.sicht.x1;
	y0 = l.y0 > f.sicht.y0 ? l.y0 : f.sicht.y0;
	y1 = l.y1 < f.sicht.y1 ? l.y1 : f.sicht.y1;
	for (int y = y0; y < y1 && x1 > x0; y++) {
		const uint16_t *q = t->px + (size_t)(y - l.y0) * (size_t)(l.x1 - l.x0) + (x0 - l.x0);
		if (f.rgb565) {
			memcpy(f.ptr + (size_t)y * f.zeile + (size_t)x0 * 2, q, (size_t)(x1 - x0) * 2);
		} else {
			for (int x = x0; x < x1; x++, q++) {
				uint32_t r = (*q >> 11) * 255u / 31, g = (*q >> 5 & 63) * 255u / 63, bl = (*q & 31) * 255u / 31;
				nsfb_plot_point(nsfb, x, y, 0xFF000000u | bl << 16 | g << 8 | r);
			}
		}
	}
}

/* Bedienelement an der Stelle des Widgets zeichnen */
void ns_flaeche_malen(fbtk_widget_t *w, enum ns_art art, int zeichen, unsigned zustand, const char *text, int t0, int t1)
{
	nsfb_t *nsfb = fbtk_get_nsfb(w);
	nsfb_bbox_t l;
	if (!fbtk_get_bbox(w, &l) || l.x1 <= l.x0 || l.y1 <= l.y0)
		return;
	if (ns_nativ_fenster(nsfb)) {
		nsfb_bbox_t s;
		nsfb_plot_get_clip(nsfb, &s);
		ns_malen_fenster(art, zeichen, zustand, text, (int32_t[4]){ l.x0, l.y0, l.x1 - l.x0, l.y1 - l.y0 },
				 (int32_t[4]){ s.x0, s.y0, s.x1, s.y1 }, t0, t1);
	} else {
		const bool nativ = ns_nativ_ist(nsfb);
		struct teil t = { l, NULL };
		uint16_t *px;
		if (nativ)
			t.l = (nsfb_bbox_t){ ns_nativ_x(l.x0), ns_nativ_y(l.y0), ns_nativ_x(l.x1), ns_nativ_y(l.y1) };
		t.px = px = malloc((size_t)(t.l.x1 - t.l.x0) * (size_t)(t.l.y1 - t.l.y0) * 2);
		if (px == NULL)
			return;
		ns_malen(art, zeichen, zustand, text, l.x0, l.y0, l.x1 - l.x0, l.y1 - l.y0, t0, t1, ns_nativ_mass(nsfb), px);
		if (nativ)
			ns_nativ_malen(nsfb, t.l, teil_setzen, &t);
		else
			teil_setzen(nsfb, &t);
		free(px);
	}
}

/* Knopf der Werkzeugleiste oder einer Liste */
struct knopf {
	enum ns_art art;
	enum ns_zeichen zeichen;
	unsigned zustand;
	struct gui_window *gw;
	fbtk_callback klick;
	void *pw;
	int t0, t1;
	char text[160];
};

/* gerade gedrückter Knopf */
static fbtk_widget_t *gedrueckt;

static void druck_setzen(fbtk_widget_t *w)
{
	fbtk_widget_t *alt = gedrueckt;
	if (alt == w)
		return;
	gedrueckt = w;
	if (alt != NULL)
		fbtk_request_redraw(alt);
	if (w != NULL)
		fbtk_request_redraw(w);
}

static int knopf_malen(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	struct knopf *k = fbtk_get_userpw(w);
	unsigned zu;
	int z;
	char zahl[12];
	const char *text;
	(void)cbi;
	if (k == NULL)
		return 0;
	zu = k->zustand | (gedrueckt == w ? NS_ZU_GEDRUECKT : 0);
	z = k->zeichen;
	text = k->text;
	if (k->gw != NULL) {
		struct browser_window *bw = k->gw->bw;
		switch (k->zeichen) {
		case NS_Z_ZURUECK:
			if (!ns_js_verlauf(bw, -1, false) && !browser_window_back_available(bw))
				zu |= NS_ZU_AUS;
			ns_zurueck_melden((zu & NS_ZU_AUS) == 0);
			break;
		case NS_Z_VOR:
			if (!ns_js_verlauf(bw, 1, false) && !browser_window_forward_available(bw))
				zu |= NS_ZU_AUS;
			break;
		case NS_Z_LADEN:
			/* während des Ladens: anhalten */
			if (k->gw->throbber_index >= 0)
				z = NS_Z_ZU;
			break;
		case NS_Z_STERN:
			if (ns_gemerkt(bw)) {
				z = NS_Z_STERN_VOLL;
				zu |= NS_ZU_GEWAEHLT;
			}
			break;
		default:
			break;
		}
		if (k->art == NS_ART_TABS) {
			snprintf(zahl, sizeof zahl, "%d", ns_tab_anzahl());
			text = zahl;
		}
	}
	ns_flaeche_malen(w, k->art, z, zu, text, k->t0, k->t1);
	return 0;
}

static int knopf_klick(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	struct knopf *k = fbtk_get_userpw(w);
	fbtk_callback_info c = *cbi;
	if (k == NULL || k->klick == NULL)
		return 0;
	if (cbi->event->type == NSFB_EVENT_KEY_DOWN)
		druck_setzen(w);
	else if (cbi->event->type == NSFB_EVENT_KEY_UP)
		druck_setzen(NULL);
	ns_adresse_abbrechen();
	c.context = k->pw;
	return k->klick(w, &c);
}

static int knopf_verlassen(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	(void)cbi;
	if (gedrueckt == w)
		druck_setzen(NULL);
	return 0;
}

static int knopf_weg(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	(void)cbi;
	if (gedrueckt == w)
		gedrueckt = NULL;
	free(fbtk_get_userpw(w));
	return 0;
}

fbtk_widget_t *ns_knopf_anlegen(fbtk_widget_t *eltern, int x, int y, int b, int h, enum ns_art art, enum ns_zeichen zeichen, const char *text,
				unsigned zustand, fbtk_callback klick, void *pw, struct gui_window *gw)
{
	fbtk_widget_t *w;
	struct knopf *k = calloc(1, sizeof *k);
	if (k == NULL)
		return NULL;
	k->art = art;
	k->zeichen = zeichen;
	k->zustand = zustand;
	k->klick = klick;
	k->pw = pw;
	k->gw = gw;
	k->t0 = -1;
	snprintf(k->text, sizeof k->text, "%s", text != NULL ? text : "");
	w = fbtk_create_user(eltern, x, y, b, h, k);
	if (w == NULL) {
		free(k);
		return NULL;
	}
	fbtk_set_handler(w, FBTK_CBT_REDRAW, knopf_malen, NULL);
	fbtk_set_handler(w, FBTK_CBT_DESTROY, knopf_weg, NULL);
	fbtk_set_handler(w, FBTK_CBT_POINTERLEAVE, knopf_verlassen, NULL);
	if (klick != NULL)
		fbtk_set_handler(w, FBTK_CBT_CLICK, knopf_klick, NULL);
	return w;
}

void ns_knopf_text(fbtk_widget_t *w, const char *text, int t0, int t1)
{
	struct knopf *k = w != NULL ? fbtk_get_userpw(w) : NULL;
	if (k == NULL)
		return;
	snprintf(k->text, sizeof k->text, "%s", text);
	k->t0 = t0;
	k->t1 = t1;
	fbtk_request_redraw(w);
}

/* Grund der Werkzeugleiste und der Listen: das Glas des Fensters */
int ns_grund_malen(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	(void)cbi;
	ns_flaeche_malen(w, NS_ART_GRUND, NS_Z_KEINS, 0, NULL, 0, 0);
	return 0;
}

/* Knopf „Neu laden“; während des Ladens hält er an */
int ns_laden_klick(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	struct gui_window *gw = cbi->context;
	(void)w;
	if (cbi->event->type != NSFB_EVENT_KEY_UP || gw == NULL)
		return 0;
	if (gw->throbber_index >= 0)
		browser_window_stop(gw->bw);
	else
		browser_window_reload(gw->bw, true);
	return 1;
}

#if UINTPTR_MAX <= 0xFFFFFFFFu
extern int ns_menue(const char *texte, int x, int y);

/* Einträge des Menüs: Was gerade nichts täte, fehlt */
enum wahl { W_LISTE, W_TAB, W_START, W_KOPIEREN, W_ZOOM, W_JS };

static struct {
	char texte[256];
	uint8_t was[8];
	unsigned n;
} menue;

static void eintrag(enum wahl w, const char *de, const char *en)
{
	size_t l = strlen(menue.texte);
	snprintf(menue.texte + l, sizeof menue.texte - l, "%s\n", ns_deutsch() ? de : en);
	menue.was[menue.n++] = w;
}

/* aus der Ereignisschleife, nicht aus dem Klick heraus: das Menü wartet auf
 * eine Wahl */
static void menue_spaeter(void *p)
{
	struct gui_window *gw = NULL;
	nsurl *u;
	int i;
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g == p)
			gw = g;
	if (gw == NULL)
		return;
	menue.n = 0;
	menue.texte[0] = '\0';
	eintrag(W_LISTE, "Lesezeichen und Verlauf", "Bookmarks and history");
	eintrag(W_TAB, "Neuer Tab", "New tab");
	eintrag(W_START, "Startseite", "Home page");
	u = ns_seite_adresse(gw->bw);
	if (u != NULL && ns_adresse_zeigen(nsurl_access(u))[0] != '\0')
		eintrag(W_KOPIEREN, "Adresse kopieren", "Copy address");
	if (browser_window_get_scale(gw->bw) != 1.0f)
		eintrag(W_ZOOM, "Zoom 100 %", "Zoom 100 %");
	if (ns_ohne_js_an(gw->bw))
		eintrag(W_JS, "Mit JavaScript laden", "Load with JavaScript");
	else
		eintrag(W_JS, "Ohne JavaScript laden", "Load without JavaScript");
	i = ns_menue(menue.texte, fbtk_get_width(gw->window), fbtk_get_height(gw->toolbar));
	if (i < 0)
		return;
	switch (menue.was[i]) {
	case W_LISTE: ns_liste_oeffnen(gw->bw); break;
	case W_TAB: ns_tab_oeffnen(); break;
	case W_START: ns_startseite(gw->bw); break;
	case W_KOPIEREN: ns_adresse_kopieren(gw); break;
	case W_ZOOM: browser_window_set_scale(gw->bw, 1.0f, true); break;
	case W_JS: ns_ohne_js_umschalten(gw->bw); break;
	default: break;
	}
}
#endif

/* Knopf „Menü“ */
int ns_menue_klick(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	struct gui_window *gw = cbi->context;
	(void)w;
	if (cbi->event->type != NSFB_EVENT_KEY_UP || gw == NULL)
		return 0;
#if UINTPTR_MAX <= 0xFFFFFFFFu
	framebuffer_schedule(0, menue_spaeter, gw);
#else
	/* PC-Tests ohne Kern: gleich die Liste */
	ns_liste_oeffnen(gw->bw);
#endif
	return 1;
}
