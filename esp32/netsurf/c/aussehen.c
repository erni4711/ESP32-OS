/* ESP32-OS (Z83): Aussehen des Browsers.
 *
 * Schrift: statt der Pixelschrift 8 × 16 des Framebuffer-Frontends die
 * geglättete Schrift des Systems (Inter, für Code JetBrains Mono) in den
 * Grössen 13 bis 34; Kursiv entsteht durch Schrägstellen. Zeichen, die sie
 * nicht hat (z. B. Chinesisch), kommen weiter aus der Pixelschrift.
 *
 * Bedienelemente: Werkzeugleiste (Zurück, Vor, Neu laden/Anhalten, Adresse,
 * Merken, Tabs, Menü), Listen und Bildlaufleisten. Gezeichnet werden sie von
 * src/aussehen.rs mit den Bausteinen der Oberfläche in einen Puffer, den
 * diese Datei in die Fläche von NetSurf setzt.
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

/* wie src/aussehen.rs */
struct ns_glyphe {
	int vorschub, dx, dy, b, h;
	const uint8_t *px;
};
extern uint32_t ns_aussehen_stand(void);
extern bool ns_glyphe_holen(uint8_t kennung, uint32_t c, struct ns_glyphe *aus);
extern void ns_malen(int art, int zeichen, uint32_t zustand, const char *text, int x, int y, int w, int h, int t0, int t1, uint16_t *aus);

/* c/lesezeichen.c, c/ohne_js.c, c/tabs.c */
bool ns_gemerkt(struct browser_window *bw);
void ns_liste_oeffnen(struct browser_window *bw);
void ns_ohne_js_umschalten(struct browser_window *bw);
bool ns_ohne_js_an(struct browser_window *bw);
void ns_startseite(struct browser_window *bw);
void ns_tab_oeffnen(void);
int ns_tab_anzahl(void);
bool ns_deutsch(void);

/* ---------------------------------------------------------------- Schrift */

/* Entscheid beim Start: alle Breiten und das Zeichnen müssen zusammenpassen */
static bool glatt;

/* Vorschübe der ersten Zeichen je Schrift (0 = noch nicht geholt, sonst
 * Vorschub + 1): die Breiten werden beim Layout sehr oft gebraucht */
#define VORRAT 0x180
#define KENNUNGEN 24
static uint8_t vorrat[KENNUNGEN][VORRAT];

void ns_schrift_start(void)
{
	glatt = ns_glatt();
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
	/* Ersatz für Zeichen, die der Schrift fehlen: feste Zelle */
	uint8_t ersatz;
};

static struct schnitt waehlen(const plot_font_style_t *stil)
{
	struct schnitt s = { 12, 1, false, false, 1 };
	bool fett = stil->weight >= 600;
	/* Punkt mal PLOT_STYLE_SCALE → Bildpunkte bei 90 dpi */
	int px = (int)((int64_t)stil->size * FBTK_DPI / 72 / PLOT_STYLE_SCALE);
	s.schraeg = (stil->flags & (FONTF_ITALIC | FONTF_OBLIQUE)) != 0;
	/* sehr gross (Vergrössern mit zwei Fingern): halbe Grösse, doppelt */
	if (px >= 46) {
		s.mal = 2;
		px /= 2;
	}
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
	/* Trennstelle, Verbinder und Richtungszeichen */
	return c != 0xAD && !(c >= 0x200b && c <= 0x200f) && c != 0xFEFF && c != 0x2060;
}

/* Zeichen holen: Schrift, bei fehlenden Zeichen Ersatz mit fester Zelle
 * (Griechisch, Kyrillisch), dann die grosse fette statt der gewöhnlichen */
static bool holen(const struct schnitt *s, uint32_t c, struct ns_glyphe *g)
{
	if (c == '\t' || c == '\n' || c == '\r' || c == 0x2009 || c == 0x202F || c == 0x3000)
		c = ' ';
	if (c == 0x2010 || c == 0x2011)
		c = '-';
	if (ns_glyphe_holen(s->kennung, c, g))
		return true;
	if (s->kennung == 16 && ns_glyphe_holen(23, c, g))
		return true;
	return ns_glyphe_holen(s->ersatz, c, g) || ns_glyphe_holen(1, c, g);
}

static int vorschub(const struct schnitt *s, uint32_t c)
{
	struct ns_glyphe g;
	int v;
	if (c < VORRAT && s->kennung < KENNUNGEN && vorrat[s->kennung][c] != 0)
		return (vorrat[s->kennung][c] - 1) * s->mal;
	if (!sichtbar(c))
		v = 0;
	else if (holen(s, c, &g))
		v = g.vorschub;
	else
		v = FB_FONT_WIDTH * (s->ersatz == 2 ? 2 : 1);
	if (c < VORRAT && s->kennung < KENNUNGEN && v < 255)
		vorrat[s->kennung][c] = (uint8_t)(v + 1);
	return v * s->mal;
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
	*breite = b;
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
		if (x < b + (v + 1) / 2)
			break;
		b += v;
		i = utf8_next(text, n, i);
	}
	*stelle = i;
	*ist_x = b;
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
			leer_x = b;
		}
		b += vorschub(&s, utf8_to_ucs4(text + i, n - i));
		if (b > x && leer != 0) {
			/* passt nicht mehr: zurück zum letzten Leerzeichen */
			*ist_x = leer_x;
			*stelle = leer;
			return NSERROR_OK;
		}
		i = utf8_next(text, n, i);
	}
	*ist_x = b;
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

/* Zeichen mit der linken oberen Ecke (x, y), `mal`-fach, in der Farbe
 * 0xAABBGGRR; `schraeg`: jede Zeile um ein Fünftel ihrer Höhe versetzt */
static void zeichnen(const struct flaeche *f, const struct ns_glyphe *g, int x, int y, int mal, bool schraeg, nsfb_colour_t farbe)
{
	const int r = farbe & 0xFF, gr = farbe >> 8 & 0xFF, bl = farbe >> 16 & 0xFF;
	for (int v = 0; v < g->h * mal; v++) {
		int zy = y + v;
		/* Abstand der Zeile von der Grundlinie */
		int dx = schraeg ? -(g->dy * mal + v) / 5 : 0;
		if (zy < f->sicht.y0 || zy >= f->sicht.y1)
			continue;
		for (int u = 0; u < g->b * mal; u++) {
			int zx = x + dx + u;
			int a = deckung(g, u / mal, v / mal);
			if (a == 0 || zx < f->sicht.x0 || zx >= f->sicht.x1)
				continue;
			if (!f->rgb565) {
				/* andere Formate (PC-Tests): Punkt mit Deckung */
				uint8_t d = (uint8_t)(a * 17);
				nsfb_bbox_t l = { zx, zy, zx + 1, zy + 1 };
				nsfb_plot_glyph8(f->nsfb, &l, &d, 1, farbe);
				continue;
			}
			{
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
	}
}

/* Text mit der Grundlinie bei `y` */
void ns_schrift_zeichnen(nsfb_t *nsfb, const plot_font_style_t *stil, int x, int y, const char *text, size_t n)
{
	const struct schnitt s = waehlen(stil);
	struct flaeche f;
	size_t i = 0;
	if (!flaeche_holen(nsfb, &f))
		return;
	while (i < n && x < f.sicht.x1) {
		uint32_t c = utf8_to_ucs4(text + i, n - i);
		int v = vorschub(&s, c);
		struct ns_glyphe g;
		i = utf8_next(text, n, i);
		if (!sichtbar(c))
			continue;
		if (x + v + 40 >= f.sicht.x0) {
			if (holen(&s, c, &g)) {
				if (g.b > 0) {
					zeichnen(&f, &g, x + g.dx * s.mal, y + g.dy * s.mal, s.mal, s.schraeg, stil->foreground);
					if (s.doppelt)
						zeichnen(&f, &g, x + g.dx * s.mal + 1, y + g.dy * s.mal, s.mal, s.schraeg, stil->foreground);
				}
			} else {
				/* Pixelschrift: kennt auch Zeichen wie Chinesisch
				 * nicht, zeigt dann aber ihre Nummer */
				int m = v / FB_FONT_WIDTH >= 2 ? 2 : 1;
				nsfb_bbox_t l = { x, y - FB_FONT_HEIGHT * m * 3 / 4, x + FB_FONT_WIDTH * m, y + FB_FONT_HEIGHT * m / 4 };
				nsfb_plot_glyph1(nsfb, &l, fb_get_glyph(c, fb_get_font_style(stil), m), FB_FONT_PITCH * m, stil->foreground);
			}
		}
		x += v;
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

/* Element in das Rechteck `l` der Fläche von NetSurf zeichnen */
static void teil_malen(nsfb_t *nsfb, nsfb_bbox_t l, enum ns_art art, int zeichen, unsigned zustand, const char *text, int t0, int t1)
{
	struct flaeche f;
	int b, h;
	uint16_t *px;
	b = l.x1 - l.x0;
	h = l.y1 - l.y0;
	if (b <= 0 || h <= 0)
		return;
	px = malloc((size_t)b * (size_t)h * 2);
	if (px == NULL)
		return;
	ns_malen(art, zeichen, zustand, text, l.x0, l.y0, b, h, t0, t1, px);
	nsfb_claim(nsfb, &l);
	if (flaeche_holen(nsfb, &f)) {
		int x0 = l.x0 > f.sicht.x0 ? l.x0 : f.sicht.x0, x1 = l.x1 < f.sicht.x1 ? l.x1 : f.sicht.x1;
		int y0 = l.y0 > f.sicht.y0 ? l.y0 : f.sicht.y0, y1 = l.y1 < f.sicht.y1 ? l.y1 : f.sicht.y1;
		for (int y = y0; y < y1 && x1 > x0; y++) {
			const uint16_t *q = px + (size_t)(y - l.y0) * (size_t)b + (x0 - l.x0);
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
	nsfb_update(nsfb, &l);
	free(px);
}

/* Höhe der Streifen, in denen grosse Flächen entstehen */
#define STREIFEN 24

void ns_flaeche_malen(fbtk_widget_t *w, enum ns_art art, int zeichen, unsigned zustand, const char *text, int t0, int t1)
{
	nsfb_t *nsfb = fbtk_get_nsfb(w);
	nsfb_bbox_t l;
	if (!fbtk_get_bbox(w, &l))
		return;
	if (art == NS_ART_GRUND) {
		/* der Grund der Tab-Liste ist fast das ganze Fenster: in
		 * Streifen, damit dafür kein grosser Block frei sein muss –
		 * man schliesst Tabs ja gerade, wenn der Speicher knapp ist */
		for (int y = l.y0; y < l.y1; y += STREIFEN) {
			nsfb_bbox_t s = l;
			s.y0 = y;
			s.y1 = y + STREIFEN < l.y1 ? y + STREIFEN : l.y1;
			teil_malen(nsfb, s, art, zeichen, zustand, text, t0, t1);
		}
		return;
	}
	teil_malen(nsfb, l, art, zeichen, zustand, text, t0, t1);
}

/* Stil, Design, Glas, Akzentfarbe oder Hintergrund gewechselt (Ereignis
 * „Neuzeichnen“ des Fensters): die Bedienelemente stehen noch im alten
 * Aussehen in der Fläche – alles neu zeichnen */
void ns_aussehen_pruefen(void)
{
	static uint32_t stand;
	uint32_t neu = ns_aussehen_stand();
	if (stand != 0 && neu != stand)
		for (struct gui_window *g = window_list; g != NULL; g = g->next)
			fbtk_request_redraw(g->window);
	stand = neu;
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
			if (!browser_window_back_available(bw))
				zu |= NS_ZU_AUS;
			ns_zurueck_melden((zu & NS_ZU_AUS) == 0);
			break;
		case NS_Z_VOR:
			if (!browser_window_forward_available(bw))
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

/* aus der Ereignisschleife, nicht aus dem Klick heraus: das Menü wartet auf
 * eine Wahl */
static void menue_spaeter(void *p)
{
	char texte[256];
	struct gui_window *gw = NULL;
	bool de = ns_deutsch();
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g == p)
			gw = g;
	if (gw == NULL)
		return;
	snprintf(texte, sizeof texte, "%s\n%s\n%s\n%s", de ? "Lesezeichen und Verlauf" : "Bookmarks and history", de ? "Neuer Tab" : "New tab",
		 de ? "Startseite" : "Home page",
		 ns_ohne_js_an(gw->bw) ? (de ? "Mit JavaScript laden" : "Load with JavaScript")
				       : (de ? "Ohne JavaScript laden" : "Load without JavaScript"));
	switch (ns_menue(texte, fbtk_get_width(gw->window), fbtk_get_height(gw->toolbar))) {
	case 0: ns_liste_oeffnen(gw->bw); break;
	case 1: ns_tab_oeffnen(); break;
	case 2: ns_startseite(gw->bw); break;
	case 3: ns_ohne_js_umschalten(gw->bw); break;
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
