/* ESP32-OS (H4): Zeichnen in echten Displaypunkten (Erklärung in nativ.h).
 *
 * Die Tafel der Zeichenfunktionen der Fläche bekommt eigene Einträge. Sie
 * rechnen die Koordinaten um, leihen das Bild und rufen dann die Funktion
 * von libnsfb auf, für die so lange alles in Gerätepunkten gilt. Nur Bilder
 * zeichnet libnsfb nicht: es vergrössert Punkt für Punkt, hier wird
 * gefiltert (bild_malen). */
#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

#include <libnsfb.h>
#include <libnsfb_plot.h>
#include <libnsfb_plot_util.h>
#include "nsfb.h"
#include "plot.h"

#include "nativ.h"

static nsfb_t *anzeige;
static ns_leihen_fn leihen;
static void (*fertig)(void);
/* Zeichenfunktionen von libnsfb */
static nsfb_plotter_fns_t original;

/* Massstab und Lage der Fläche im Fenster, bei jedem Leihen erneuert */
static int mass = 4, ox, oy;

/* Umrechnung für die Seite (ns_nativ_seite) */
static struct {
	bool an, da; /* `da`: Lage gilt, auch wenn nichts umzurechnen ist */
	int x, y, sx, sy;
	nsfb_bbox_t grenze; /* Gerätepunkte */
} seite;

static inline int kante(int x)
{
	return (int)(((int64_t)x * mass) >> 2);
}

int ns_nativ_x(int x)
{
	if (seite.an)
		return kante(seite.x + ox) - kante(ox) + kante(x - seite.x + seite.sx) - kante(seite.sx);
	return kante(x + ox) - kante(ox);
}

int ns_nativ_y(int y)
{
	if (seite.an)
		return kante(seite.y + oy) - kante(oy) + kante(y - seite.y + seite.sy) - kante(seite.sy);
	return kante(y + oy) - kante(oy);
}

void ns_nativ_in_seite(int *x, int *y)
{
	*x = seite.da ? kante(seite.sx) + kante(ox) - kante(seite.x + ox) : 0;
	*y = seite.da ? kante(seite.sy) + kante(oy) - kante(seite.y + oy) : 0;
}

static nsfb_bbox_t kasten(const nsfb_bbox_t *b)
{
	nsfb_bbox_t k = { ns_nativ_x(b->x0), ns_nativ_y(b->y0), ns_nativ_x(b->x1), ns_nativ_y(b->y1) };
	return k;
}

static void schneiden(nsfb_bbox_t *a, const nsfb_bbox_t *b)
{
	if (b->x0 > a->x0)
		a->x0 = b->x0;
	if (b->y0 > a->y0)
		a->y0 = b->y0;
	if (b->x1 < a->x1)
		a->x1 = b->x1;
	if (b->y1 < a->y1)
		a->y1 = b->y1;
}

static bool leer(const nsfb_bbox_t *b)
{
	return b->x0 >= b->x1 || b->y0 >= b->y1;
}

bool ns_nativ_ist(const nsfb_t *nsfb)
{
	return nsfb != NULL && nsfb == anzeige;
}

int ns_nativ_mass(const nsfb_t *nsfb)
{
	return nsfb == anzeige ? mass : 4;
}

bool ns_nativ_fenster(const nsfb_t *nsfb)
{
	if (nsfb != anzeige || fertig == NULL)
		return false;
	leihen(NULL, NULL);
	return true;
}

/* --------------------------------------------------------------- Leihen */

struct zug {
	void (*f)(nsfb_t *nsfb, void *pw);
	void *pw;
	nsfb_bbox_t wo;
};

static void mit_ziel(void *pw, struct ns_ziel *z)
{
	const struct zug *a = pw;
	nsfb_t *nsfb = anzeige;
	nsfb_bbox_t clip = nsfb->clip, k = { z->x0, z->y0, z->x1, z->y1 };
	struct nsfb_plotter_fns_s *tafel = nsfb->plotter_fns;
	mass = z->mass;
	ox = z->ox;
	oy = z->oy;
	{
		nsfb_bbox_t c = kasten(&clip);
		schneiden(&k, &c);
	}
	if (seite.an)
		schneiden(&k, &seite.grenze);
	schneiden(&k, &a->wo);
	if (leer(&k)) {
		z->x1 = z->x0;
		return;
	}
	nsfb->clip = k;
	nsfb->ptr = (uint8_t *)z->px;
	nsfb->linelen = z->zeile;
	nsfb->plotter_fns = &original;
	a->f(nsfb, a->pw);
	nsfb->plotter_fns = tafel;
	nsfb->clip = clip;
	nsfb->ptr = NULL;
	z->x0 = k.x0;
	z->y0 = k.y0;
	z->x1 = k.x1;
	z->y1 = k.y1;
}

void ns_nativ_malen(nsfb_t *nsfb, nsfb_bbox_t wo, void (*f)(nsfb_t *nsfb, void *pw), void *pw)
{
	struct zug z = { f, pw, wo };
	(void)nsfb;
	if (!leer(&wo))
		leihen(mit_ziel, &z);
}

/* ------------------------------------------- Flächen, Linien, Vielecke */

struct form {
	nsfb_bbox_t b;
	nsfb_colour_t farbe;
	const int *punkte;
	unsigned n;
	const nsfb_bbox_t *linien;
	nsfb_plot_pen_t *stift;
};

static void f_flaeche(nsfb_t *nsfb, void *pw)
{
	struct form *f = pw;
	original.fill(nsfb, &f->b, f->farbe);
}

static bool n_fill(nsfb_t *nsfb, nsfb_bbox_t *rect, nsfb_colour_t c)
{
	struct form f = { .b = kasten(rect), .farbe = c };
	ns_nativ_malen(nsfb, f.b, f_flaeche, &f);
	return true;
}

/* Eine Linie ist überall einen logischen Punkt dick */
/* Schräge Linie, `dick` Punkte nebeneinander quer zur Richtung. libnsfb
 * fängt am Rand des Ausschnitts neu zu zählen an; hier hängt jeder Punkt nur
 * von der ganzen Linie ab, damit nach dem Rollen beide Teile passen */
static void schraeg(nsfb_t *nsfb, const nsfb_bbox_t *l, int dick, nsfb_colour_t farbe)
{
	const nsfb_bbox_t *c = &nsfb->clip;
	int dx = l->x1 - l->x0, dy = l->y1 - l->y0, i, bis;
	bool flach = abs(dx) >= abs(dy);
	int n = flach ? abs(dx) : abs(dy);
	int von = flach ? l->x0 : l->y0, a = flach ? c->x0 : c->y0, b = flach ? c->x1 : c->y1;
	bool vor = (flach ? dx : dy) > 0;
	if (n == 0)
		return;
	i = vor ? a - von : von - b + 1;
	bis = vor ? b - 1 - von : von - a;
	if (i < 0)
		i = 0;
	if (bis > n)
		bis = n;
	for (; i <= bis; i++) {
		int64_t quer = (int64_t)(flach ? dy : dx) * 2 * i + n;
		int q = (int)(quer / (2 * (int64_t)n)) - (quer % (2 * (int64_t)n) < 0);
		int x = flach ? l->x0 + (vor ? i : -i) : l->x0 + q;
		int y = flach ? l->y0 + q : l->y0 + (vor ? i : -i);
		nsfb_bbox_t p = { x, y, x + (flach ? 1 : dick), y + (flach ? dick : 1) };
		original.fill(nsfb, &p, farbe);
	}
}

/* Dasselbe im Massstab 1: dieselben Punkte wie libnsfb ohne Ausschnitt */
static void schraeg_eins(nsfb_t *nsfb, const nsfb_bbox_t *l, nsfb_colour_t farbe)
{
	int64_t dx = abs(l->x1 - l->x0), dy = abs(l->y1 - l->y0), n = dx > dy ? dx : dy;
	bool links = l->x0 < l->x1;
	int x = links ? l->x0 : l->x1, y = links ? l->y0 : l->y1;
	int auf = (links ? l->y1 : l->y0) < y ? -1 : 1;
	for (int64_t i = 0; i < n; i++) {
		int px = x + (int)(dx >= dy ? i : (n / 2 + i * dx) / n);
		int py = y + auf * (int)(dx >= dy ? (n / 2 + i * dy) / n : i);
		nsfb_bbox_t p = { px, py, px + 1, py + 1 };
		original.fill(nsfb, &p, farbe);
	}
}

static void f_linien(nsfb_t *nsfb, void *pw)
{
	const struct form *f = pw;
	int dick = (mass + 2) >> 2;
	for (unsigned i = 0; i < f->n; i++) {
		nsfb_bbox_t l = f->linien[i], r;
		if (l.y0 != l.y1 && l.x0 != l.x1) {
			r = kasten(&l);
			if (mass == 4)
				schraeg_eins(nsfb, &r, f->stift->stroke_colour);
			else
				schraeg(nsfb, &r, dick, f->stift->stroke_colour);
			continue;
		}
		/* (libnsfb liesse am Rand des Ausschnitts den letzten Punkt weg:
		 * eine Lücke zwischen zwei Streifen, H6) */
		r.x0 = l.x0 < l.x1 ? l.x0 : l.x1;
		r.y0 = l.y0 < l.y1 ? l.y0 : l.y1;
		r.x1 = l.y0 == l.y1 ? (l.x0 < l.x1 ? l.x1 : l.x0) : r.x0 + 1;
		r.y1 = l.y0 == l.y1 ? r.y0 + 1 : (l.y0 < l.y1 ? l.y1 : l.y0);
		r = kasten(&r);
		original.fill(nsfb, &r, f->stift->stroke_colour);
	}
}

static bool n_line(nsfb_t *nsfb, int linec, nsfb_bbox_t *line, nsfb_plot_pen_t *pen)
{
	struct form f = { .linien = line, .n = linec > 0 ? (unsigned)linec : 0, .stift = pen };
	nsfb_bbox_t um = { INT_MAX, INT_MAX, INT_MIN, INT_MIN };
	for (int i = 0; i < linec; i++) {
		const nsfb_bbox_t *l = &line[i];
		um.x0 = l->x0 < um.x0 ? l->x0 : um.x0;
		um.x0 = l->x1 < um.x0 ? l->x1 : um.x0;
		um.y0 = l->y0 < um.y0 ? l->y0 : um.y0;
		um.y0 = l->y1 < um.y0 ? l->y1 : um.y0;
		um.x1 = l->x0 > um.x1 ? l->x0 : um.x1;
		um.x1 = l->x1 > um.x1 ? l->x1 : um.x1;
		um.y1 = l->y0 > um.y1 ? l->y0 : um.y1;
		um.y1 = l->y1 > um.y1 ? l->y1 : um.y1;
	}
	if (linec <= 0)
		return true;
	um.x1 += 2;
	um.y1 += 2;
	ns_nativ_malen(nsfb, kasten(&um), f_linien, &f);
	return true;
}

static void f_vieleck(nsfb_t *nsfb, void *pw)
{
	struct form *f = pw;
	original.polygon(nsfb, f->punkte, f->n, f->farbe);
}

static bool n_polygon(nsfb_t *nsfb, const int *p, unsigned int n, nsfb_colour_t fill)
{
	int fest[32], *q = fest;
	struct form f = { .n = n, .farbe = fill };
	if (n <= 2)
		return true;
	if (n > 16) {
		q = malloc(n * 2 * sizeof *q);
		if (q == NULL)
			return false;
	}
	f.b.x0 = f.b.x1 = ns_nativ_x(p[0]);
	f.b.y0 = f.b.y1 = ns_nativ_y(p[1]);
	for (unsigned i = 0; i < n; i++) {
		int x = q[2 * i] = ns_nativ_x(p[2 * i]), y = q[2 * i + 1] = ns_nativ_y(p[2 * i + 1]);
		f.b.x0 = x < f.b.x0 ? x : f.b.x0;
		f.b.y0 = y < f.b.y0 ? y : f.b.y0;
		f.b.x1 = x > f.b.x1 ? x : f.b.x1;
		f.b.y1 = y > f.b.y1 ? y : f.b.y1;
	}
	f.b.x1++;
	f.b.y1++;
	f.punkte = q;
	ns_nativ_malen(nsfb, f.b, f_vieleck, &f);
	if (q != fest)
		free(q);
	return true;
}

static void f_kreis(nsfb_t *nsfb, void *pw)
{
	struct form *f = pw;
	original.ellipse_fill(nsfb, &f->b, f->farbe);
}

static void f_ring(nsfb_t *nsfb, void *pw)
{
	struct form *f = pw;
	for (int d = 0; d < (int)f->n && f->b.x1 - f->b.x0 >= 2 && f->b.y1 - f->b.y0 >= 2; d++) {
		original.ellipse(nsfb, &f->b, f->farbe);
		f->b.x0++;
		f->b.y0++;
		f->b.x1--;
		f->b.y1--;
	}
}

static bool kreis(nsfb_t *nsfb, const nsfb_bbox_t *b, nsfb_colour_t c, void (*f)(nsfb_t *, void *))
{
	struct form k = { .b = kasten(b), .farbe = c, .n = (unsigned)(mass + 2) >> 2 };
	nsfb_bbox_t wo = k.b;
	/* der Rand rechts und unten gehört dazu */
	wo.x1++;
	wo.y1++;
	ns_nativ_malen(nsfb, wo, f, &k);
	return true;
}

static bool n_ellipse(nsfb_t *nsfb, nsfb_bbox_t *b, nsfb_colour_t c)
{
	return kreis(nsfb, b, c, f_ring);
}

static bool n_ellipse_fill(nsfb_t *nsfb, nsfb_bbox_t *b, nsfb_colour_t c)
{
	return kreis(nsfb, b, c, f_kreis);
}

static void f_punkt(nsfb_t *nsfb, void *pw)
{
	const struct form *f = pw;
	for (int y = f->b.y0; y < f->b.y1; y++)
		for (int x = f->b.x0; x < f->b.x1; x++)
			original.point(nsfb, x, y, f->farbe);
}

static bool n_point(nsfb_t *nsfb, int x, int y, nsfb_colour_t c)
{
	nsfb_bbox_t l = { x, y, x + 1, y + 1 };
	struct form f = { .b = kasten(&l), .farbe = c };
	ns_nativ_malen(nsfb, f.b, f_punkt, &f);
	return true;
}

/* -------------------------------------------------------------- Schrift */

void ns_nativ_pixelzeichen(nsfb_t *nsfb, int x, int y, int b, int h, const uint8_t *bits, int zeile, int m, uint32_t farbe)
{
	for (int v = 0; v < h; v++, bits += zeile) {
		for (int u = 0; u < b; u++) {
			int ab = u;
			while (u < b && bits[u / 8] & (0x80 >> (u % 8)))
				u++;
			if (u > ab) {
				nsfb_bbox_t r = { x + (ab * m >> 2), y + (v * m >> 2), x + (u * m >> 2), y + ((v + 1) * m >> 2) };
				nsfb_plot_rectangle_fill(nsfb, &r, farbe);
			}
		}
	}
}

struct zeichen {
	nsfb_bbox_t b;
	int x, y; /* linke obere Ecke in Gerätepunkten */
	const uint8_t *px;
	int zeile;
	nsfb_colour_t farbe;
};

static void f_zeichen1(nsfb_t *nsfb, void *pw)
{
	const struct zeichen *z = pw;
	ns_nativ_pixelzeichen(nsfb, z->x, z->y, z->b.x1 - z->b.x0, z->b.y1 - z->b.y0, z->px, z->zeile, mass, z->farbe);
}

static void f_zeichen8(nsfb_t *nsfb, void *pw)
{
	const struct zeichen *z = pw;
	for (int y = z->b.y0; y < z->b.y1; y++) {
		const uint8_t *p = z->px + (ptrdiff_t)(y - z->b.y0) * z->zeile;
		for (int x = z->b.x0; x < z->b.x1; x++) {
			nsfb_bbox_t l = { x, y, x + 1, y + 1 };
			struct form f = { .b = kasten(&l), .farbe = (z->farbe & 0xFFFFFF) | (nsfb_colour_t)p[x - z->b.x0] << 24 };
			if (p[x - z->b.x0] != 0)
				f_punkt(nsfb, &f);
		}
	}
}

static bool zeichen(nsfb_t *nsfb, const nsfb_bbox_t *loc, const uint8_t *pixel, int zeile, nsfb_colour_t c, void (*f)(nsfb_t *, void *))
{
	struct zeichen z = { *loc, ns_nativ_x(loc->x0), ns_nativ_y(loc->y0), pixel, zeile, c };
	nsfb_bbox_t wo = kasten(loc);
	wo.x1++;
	wo.y1++;
	ns_nativ_malen(nsfb, wo, f, &z);
	return true;
}

static bool n_glyph1(nsfb_t *nsfb, nsfb_bbox_t *loc, const uint8_t *pixel, int pitch, nsfb_colour_t c)
{
	return zeichen(nsfb, loc, pixel, pitch >> 3, c, f_zeichen1);
}

static bool n_glyph8(nsfb_t *nsfb, nsfb_bbox_t *loc, const uint8_t *pixel, int pitch, nsfb_colour_t c)
{
	return zeichen(nsfb, loc, pixel, pitch, c, f_zeichen8);
}

/* --------------------------------------------------------------- Bilder */

/* Eine Richtung eines Bilds: `s` Punkte der Quelle auf `d` Gerätepunkte.
 * Verkleinert wird der Schnitt über die ganze Fläche, vergrössert zwischen
 * den Nachbarn gerechnet. Alle Gewichte zusammen sind 65536. */
struct achse {
	int s, d;
	uint32_t schritt; /* Quellpunkte je Gerätepunkt, 16.16 */
	uint32_t mitte;	  /* Gewicht eines Punkts, der ganz darin liegt */
};

/* Quellpunkte zu einem Gerätepunkt: `n` ab `ab` */
struct stelle {
	int ab, n;
	uint32_t erste, letzte;
};

static struct achse achse(int s, int d)
{
	struct achse a = { s, d, ((uint32_t)s << 16) / (uint32_t)d, 0 };
	if (s > d)
		a.mitte = (uint32_t)(((uint64_t)1 << 32) / a.schritt);
	return a;
}

static struct stelle stelle(const struct achse *a, int i)
{
	struct stelle p = { 0, 1, 65536, 0 };
	if (a->s <= a->d) {
		int64_t m = (((int64_t)(2 * i + 1) * a->schritt) >> 1) - 32768;
		if (m <= 0)
			return p;
		p.ab = (int)(m >> 16);
		if (p.ab >= a->s - 1) {
			p.ab = a->s - 1;
		} else if ((m & 0xFFFF) != 0) {
			p.n = 2;
			p.letzte = (uint32_t)(m & 0xFFFF);
			p.erste = 65536 - p.letzte;
		}
	} else {
		uint32_t von = (uint32_t)i * a->schritt, bis = i == a->d - 1 ? (uint32_t)a->s << 16 : von + a->schritt;
		p.ab = (int)(von >> 16);
		p.n = (int)((bis - 1) >> 16) + 1 - p.ab;
		if (p.n > 1) {
			int rest;
			p.erste = (uint32_t)(((uint64_t)(65536 - (von & 0xFFFF)) * a->mitte) >> 16);
			rest = 65536 - (int)p.erste - (p.n - 2) * (int)a->mitte;
			if (rest < 0) {
				p.erste = (uint32_t)((int)p.erste + rest);
				rest = 0;
			}
			p.letzte = (uint32_t)rest;
		}
	}
	return p;
}

/* So viele Spalten auf einmal (Zwischenspeicher auf dem Stapel) */
#define SPALTEN 64

static inline uint16_t zu565(uint32_t r, uint32_t g, uint32_t b)
{
	return (uint16_t)((r & 0xF8) << 8 | (g & 0xFC) << 3 | b >> 3);
}

/* Eine Quellzeile mit dem Gewicht `wy` zu den Summen: 255 · 256 · 65536 je
 * Farbe passt in 32 Bit */
static void zeile_deckend(uint32_t (*sum)[4], const struct stelle *sp, int n, const nsfb_colour_t *q, uint32_t mitte, uint32_t wy)
{
	for (int i = 0; i < n; i++) {
		const nsfb_colour_t *p = q + sp[i].ab;
		uint32_t w = sp[i].erste, r = (*p & 255) * w, g = (*p >> 8 & 255) * w, b = (*p >> 16 & 255) * w;
		for (int k = 1; k < sp[i].n; k++) {
			w = k == sp[i].n - 1 ? sp[i].letzte : mitte;
			p++;
			r += (*p & 255) * w;
			g += (*p >> 8 & 255) * w;
			b += (*p >> 16 & 255) * w;
		}
		sum[i][0] += (r >> 8) * wy;
		sum[i][1] += (g >> 8) * wy;
		sum[i][2] += (b >> 8) * wy;
	}
}

/* Mit Durchsicht: Farben mal Deckung (bis 255 · 255) */
static void zeile_durchsichtig(uint32_t (*sum)[4], const struct stelle *sp, int n, const nsfb_colour_t *q, uint32_t mitte, uint32_t wy)
{
	for (int i = 0; i < n; i++) {
		const nsfb_colour_t *p = q + sp[i].ab;
		uint32_t r = 0, g = 0, b = 0, a = 0;
		for (int k = 0; k < sp[i].n; k++, p++) {
			uint32_t w = k == 0 ? sp[i].erste : k == sp[i].n - 1 ? sp[i].letzte : mitte, d = *p >> 24;
			if (d == 0)
				continue;
			r += (*p & 255) * d * w;
			g += (*p >> 8 & 255) * d * w;
			b += (*p >> 16 & 255) * d * w;
			a += 255 * d * w;
		}
		sum[i][0] += (r >> 16) * wy;
		sum[i][1] += (g >> 16) * wy;
		sum[i][2] += (b >> 16) * wy;
		sum[i][3] += (a >> 16) * wy;
	}
}

struct bild {
	nsfb_bbox_t loc;
	const nsfb_colour_t *px;
	int b, h, zeile;
	bool alpha;
	int nx, ny; /* Kacheln */
};

/* Bild auf den Kasten `loc` (Gerätepunkte) zeichnen, gefiltert */
static void bild_malen(nsfb_t *nsfb, const struct bild *q, const nsfb_bbox_t *loc)
{
	nsfb_bbox_t t = *loc;
	int db = loc->x1 - loc->x0, dh = loc->y1 - loc->y0;
	struct achse ax, ay;
	schneiden(&t, &nsfb->clip);
	if (leer(&t) || q->b <= 0 || q->h <= 0)
		return;
	if ((db == q->b && dh == q->h) || q->b > 0xFFFF || q->h > 0xFFFF) {
		original.bitmap(nsfb, loc, q->px, q->b, q->h, q->zeile, q->alpha);
		return;
	}
	ax = achse(q->b, db);
	ay = achse(q->h, dh);
	for (int x = t.x0; x < t.x1; x += SPALTEN) {
		int n = t.x1 - x < SPALTEN ? t.x1 - x : SPALTEN;
		struct stelle sp[SPALTEN];
		for (int i = 0; i < n; i++)
			sp[i] = stelle(&ax, x + i - loc->x0);
		for (int y = t.y0; y < t.y1; y++) {
			struct stelle z = stelle(&ay, y - loc->y0);
			uint16_t *p = (uint16_t *)(void *)(nsfb->ptr + (ptrdiff_t)y * nsfb->linelen) + x;
			uint32_t sum[SPALTEN][4];
			memset(sum, 0, (size_t)n * sizeof sum[0]);
			for (int v = 0; v < z.n; v++) {
				uint32_t wy = v == 0 ? z.erste : v == z.n - 1 ? z.letzte : ay.mitte;
				const nsfb_colour_t *zeile = q->px + (ptrdiff_t)(z.ab + v) * q->zeile;
				(q->alpha ? zeile_durchsichtig : zeile_deckend)(sum, sp, n, zeile, ax.mitte, wy);
			}
			for (int i = 0; i < n; i++) {
				const uint32_t *s = sum[i];
				if (!q->alpha) {
					p[i] = zu565((s[0] + (1u << 23)) >> 24, (s[1] + (1u << 23)) >> 24, (s[2] + (1u << 23)) >> 24);
				} else if (s[3] >> 16 != 0) {
					/* was vom Grund bleibt (0–255) */
					uint32_t rest = (255 * 255 - (s[3] >> 16) + 127) / 255, r = 0, g = 0, b = 0;
					if (rest != 0) {
						r = (p[i] >> 11) * 255u / 31 * rest;
						g = (p[i] >> 5 & 63) * 255u / 63 * rest;
						b = (p[i] & 31) * 255u / 31 * rest;
					}
					p[i] = zu565((r + (s[0] >> 16) + 127) / 255, (g + (s[1] >> 16) + 127) / 255, (b + (s[2] >> 16) + 127) / 255);
				}
			}
		}
	}
}

static void f_bild(nsfb_t *nsfb, void *pw)
{
	const struct bild *q = pw;
	nsfb_bbox_t l = kasten(&q->loc);
	bild_malen(nsfb, q, &l);
}

static void f_bild_eins(nsfb_t *nsfb, void *pw)
{
	const struct bild *q = pw;
	original.bitmap(nsfb, &q->loc, q->px, q->b, q->h, q->zeile, q->alpha);
}

static bool n_bitmap(nsfb_t *nsfb, const nsfb_bbox_t *loc, const nsfb_colour_t *pixel, int b, int h, int zeile, bool alpha)
{
	struct bild q = { *loc, pixel, b, h, zeile, alpha, 1, 1 };
	ns_nativ_malen(nsfb, kasten(loc), mass == 4 ? f_bild_eins : f_bild, &q);
	return true;
}

static void f_kacheln(nsfb_t *nsfb, void *pw)
{
	const struct bild *q = pw;
	int b = q->loc.x1 - q->loc.x0, h = q->loc.y1 - q->loc.y0;
	for (int j = 0; j < q->ny; j++) {
		nsfb_bbox_t k;
		k.y0 = ns_nativ_y(q->loc.y0 + j * h);
		k.y1 = ns_nativ_y(q->loc.y0 + (j + 1) * h);
		if (k.y1 <= nsfb->clip.y0)
			continue;
		if (k.y0 >= nsfb->clip.y1)
			break;
		for (int i = 0; i < q->nx; i++) {
			k.x0 = ns_nativ_x(q->loc.x0 + i * b);
			k.x1 = ns_nativ_x(q->loc.x0 + (i + 1) * b);
			if (k.x1 <= nsfb->clip.x0)
				continue;
			if (k.x0 >= nsfb->clip.x1)
				break;
			bild_malen(nsfb, q, &k);
		}
	}
}

static void f_kacheln_eins(nsfb_t *nsfb, void *pw)
{
	const struct bild *q = pw;
	original.bitmap_tiles(nsfb, &q->loc, q->nx, q->ny, q->px, q->b, q->h, q->zeile, q->alpha);
}

/* Das Bild `q` auf b · h Punkte verkleinert (mit malloc); NULL: kein Speicher */
static nsfb_colour_t *kachel(const struct bild *q, int b, int h)
{
	const struct achse ax = achse(q->b, b), ay = achse(q->h, h);
	nsfb_colour_t *neu = malloc((size_t)b * (size_t)h * sizeof *neu);
	for (int i = 0; neu != NULL && i < b * h; i++) {
		const struct stelle x = stelle(&ax, i % b), y = stelle(&ay, i / b);
		uint32_t s[1][4] = { { 0 } }, d = 255;
		for (int v = 0; v < y.n; v++)
			(q->alpha ? zeile_durchsichtig : zeile_deckend)(s, &x, 1, q->px + (ptrdiff_t)(y.ab + v) * q->zeile, ax.mitte,
									v == 0 ? y.erste : v == y.n - 1 ? y.letzte : ay.mitte);
		if (q->alpha)
			d = (s[0][3] >> 16) / 255;
		neu[i] = d << 24;
		for (int f = 0; f < 3 && d != 0; f++) {
			const uint32_t w = q->alpha ? (s[0][f] >> 16) / d : s[0][f] >> 24;
			neu[i] |= (w < 255 ? w : 255) << 8 * f;
		}
	}
	return neu;
}

static bool n_bitmap_tiles(nsfb_t *nsfb, const nsfb_bbox_t *loc, int tiles_x, int tiles_y, const nsfb_colour_t *pixel, int b, int h, int zeile, bool alpha)
{
	struct bild q = { *loc, pixel, b, h, zeile, alpha, tiles_x, tiles_y };
	nsfb_colour_t *klein = NULL;
	nsfb_bbox_t wo = *loc;
	if (loc->x1 <= loc->x0 || loc->y1 <= loc->y0 || tiles_x <= 0 || tiles_y <= 0)
		return true;
	wo.x1 = loc->x0 + tiles_x * (loc->x1 - loc->x0);
	wo.y1 = loc->y0 + tiles_y * (loc->y1 - loc->y0);
	if (mass != 4) {
		/* Viele Kacheln, kleiner als ihr Bild: Nur einmal alles davon lesen,
		 * sonst stünde der Browser für lange Zeit */
		const int kb = (loc->x1 - loc->x0) * mass / 4, kh = (loc->y1 - loc->y0) * mass / 4;
		if (tiles_x + tiles_y > 8 && b <= 0xFFFF && h <= 0xFFFF && kb <= b && kh <= h && (uint32_t)kb * (uint32_t)kh <= (uint32_t)b * (uint32_t)h / 2) {
			klein = kachel(&q, kb > 0 ? kb : 1, kh > 0 ? kh : 1);
			if (klein != NULL) {
				q.px = klein;
				q.b = q.zeile = kb > 0 ? kb : 1;
				q.h = kh > 0 ? kh : 1;
			} else if (tiles_x + tiles_y > 40) {
				return true;
			}
		}
		/* ein Punkt breit oder hoch (Verläufe): eine einzige Kachel */
		if (q.b == 1) {
			q.loc.x1 = wo.x1;
			q.nx = 1;
		}
		if (q.h == 1) {
			q.loc.y1 = wo.y1;
			q.ny = 1;
		}
	}
	ns_nativ_malen(nsfb, kasten(&wo), mass == 4 ? f_kacheln_eins : f_kacheln, &q);
	free(klein);
	return true;
}

/* ----------------------------------------------------- Kopieren, Lesen */

struct schub {
	nsfb_bbox_t k; /* Ziel */
	int dx, dy;    /* von dort nach hier */
};

/* Zeile für Zeile, senkrecht mit memcpy: Am Board ist memmove in
 * Vorwärtsrichtung viel langsamer (gemessen 233 KB: 5–31 ms gegen 0,8 ms
 * für 129 KB) */
static void f_schieben(nsfb_t *nsfb, void *pw)
{
	const struct schub *s = pw;
	nsfb_bbox_t z = s->k, q = nsfb->clip;
	size_t n;
	/* was schon im Bild steht */
	q.x0 += s->dx;
	q.x1 += s->dx;
	q.y0 += s->dy;
	q.y1 += s->dy;
	schneiden(&z, &nsfb->clip);
	schneiden(&z, &q);
	if (leer(&z))
		return;
	n = (size_t)(z.x1 - z.x0) * 2;
	for (int i = 0; i < z.y1 - z.y0; i++) {
		int y = s->dy > 0 ? z.y1 - 1 - i : z.y0 + i;
		uint8_t *nach = nsfb->ptr + (ptrdiff_t)y * nsfb->linelen + (ptrdiff_t)z.x0 * 2;
		const uint8_t *von = nach - (ptrdiff_t)s->dy * nsfb->linelen - (ptrdiff_t)s->dx * 2;
		if (s->dy != 0)
			memcpy(nach, von, n);
		else
			memmove(nach, von, n);
	}
}

/* im Bereich `k` (Gerätepunkte) alles um (dx, dy) schieben */
static void schieben(nsfb_t *nsfb, nsfb_bbox_t k, int dx, int dy)
{
	struct schub s = { k, dx, dy };
	nsfb_bbox_t clip = nsfb->clip;
	nsfb->clip.x0 = nsfb->clip.y0 = 0;
	nsfb->clip.x1 = nsfb->width;
	nsfb->clip.y1 = nsfb->height;
	ns_nativ_malen(nsfb, k, f_schieben, &s);
	nsfb->clip = clip;
}

static bool n_copy(nsfb_t *nsfb, nsfb_bbox_t *srcbox, nsfb_bbox_t *dstbox)
{
	nsfb_bbox_t alles, q = kasten(srcbox), z = kasten(dstbox);
	nsfb_plot_add_rect(&q, &z, &alles);
	schieben(nsfb, alles, z.x0 - q.x0, z.y0 - q.y0);
	return true;
}

void ns_nativ_schieben(nsfb_t *nsfb, nsfb_bbox_t *q, nsfb_bbox_t *z, int sx, int sy, int px, int py)
{
	nsfb_bbox_t alles;
	if (ns_nativ_mass(nsfb) == 4) {
		nsfb_plot_copy(nsfb, q, nsfb, z);
		return;
	}
	nsfb_plot_add_rect(q, z, &alles);
	schieben(nsfb, kasten(&alles), kante(sx) - kante(sx + px), kante(sy) - kante(sy + py));
}

struct lesen {
	const nsfb_bbox_t *b;
	nsfb_colour_t *aus;
};

static void f_lesen(nsfb_t *nsfb, void *pw)
{
	struct lesen *l = pw;
	for (int y = l->b->y0; y < l->b->y1; y++)
		for (int x = l->b->x0; x < l->b->x1; x++) {
			nsfb_bbox_t p = { ns_nativ_x(x), ns_nativ_y(y), ns_nativ_x(x) + 1, ns_nativ_y(y) + 1 };
			original.readrect(nsfb, &p, l->aus++);
		}
}

static bool n_readrect(nsfb_t *nsfb, nsfb_bbox_t *rect, nsfb_colour_t *buffer)
{
	struct lesen l = { rect, buffer };
	if (!nsfb_plot_clip(&nsfb->clip, rect))
		return true;
	ns_nativ_malen(nsfb, kasten(rect), f_lesen, &l);
	return true;
}

/* ------------------------------------------------------ Ausschnitt, Lage */

static bool n_set_clip(nsfb_t *nsfb, nsfb_bbox_t *clip)
{
	if (seite.an && clip != NULL) {
		/* ein Punkt über den Rand: das Raster der Seite kann vor dem
		 * Raster des Fensters enden */
		nsfb_bbox_t alles = { -1, -1, nsfb->width + 1, nsfb->height + 1 };
		if (!nsfb_plot_clip(&alles, clip))
			return false;
		nsfb->clip = *clip;
		return true;
	}
	return original.set_clip(nsfb, clip);
}

static void f_nichts(void *pw, struct ns_ziel *z)
{
	(void)pw;
	mass = z->mass;
	ox = z->ox;
	oy = z->oy;
	z->x1 = z->x0;
}

void ns_bild_fertig(void)
{
	if (fertig != NULL)
		fertig();
}

void ns_nativ_einrichten(nsfb_t *nsfb, ns_leihen_fn l, void (*zeigen)(void))
{
	nsfb_plotter_fns_t *t = nsfb != NULL ? nsfb->plotter_fns : NULL;
	anzeige = nsfb;
	mass = 4;
	fertig = NULL;
	if (t == NULL)
		return;
	leihen = l;
	fertig = zeigen;
	seite.an = false;
	original = *t;
	t->fill = n_fill;
	t->line = n_line;
	t->polygon = n_polygon;
	t->ellipse = n_ellipse;
	t->ellipse_fill = n_ellipse_fill;
	t->point = n_point;
	t->glyph1 = n_glyph1;
	t->glyph8 = n_glyph8;
	t->bitmap = n_bitmap;
	t->bitmap_tiles = n_bitmap_tiles;
	t->copy = n_copy;
	t->readrect = n_readrect;
	t->set_clip = n_set_clip;
	l(f_nichts, NULL);
}

int ns_nativ_seite(nsfb_t *nsfb, int x, int y, int b, int h, int sx, int sy)
{
	nsfb_bbox_t w = { x, y, x + b, y + h };
	const bool um = ns_nativ_mass(nsfb) != 4;
	if (um)
		seite.grenze = kasten(&w);
	seite.x = x;
	seite.y = y;
	seite.sx = sx;
	seite.sy = sy;
	seite.da = true;
	seite.an = um;
	return um;
}

void ns_nativ_seite_ende(void)
{
	seite.an = seite.da = false;
}

void ns_nativ_schleier(nsfb_t *nsfb, int x0, int y0, int x1, int y1, uint32_t farbe)
{
	const nsfb_bbox_t b = { x0, y0, x1, y1 };
	if (!leer(&b))
		nsfb_plot_bitmap(nsfb, &b, &farbe, 1, 1, 1, true);
}

void ns_nativ_rechteck(nsfb_t *nsfb, int x0, int y0, int x1, int y1, uint32_t farbe)
{
	struct form f = { .b = { x0, y0, x1, y1 }, .farbe = farbe };
	ns_nativ_malen(nsfb, f.b, f_flaeche, &f);
}
