/* ESP32-OS, Browser: SVG als Bild (`<img>`, CSS) und als `<svg>` in der Seite.
 *
 * Gezeichnet wird in Rust (kolibri::svg), in genau der Grösse, die gerade
 * gebraucht wird, und erst beim Zeichnen; die Bitmap liegt im
 * Bildzwischenspeicher (image_cache), der sie wieder verwerfen darf.
 *
 * Ein `<svg>` in der Seite wird aus dem DOM wieder zu Text und als
 * `data:`-Adresse geladen: Layout, Zwischenspeicher und Umbauten durch
 * Skripte sind dann dieselben wie bei `<img>`, und gleiche Symbole gibt es nur
 * einmal. Die Schriftfarbe (`currentColor`) und `fill` aus den Regeln der
 * Seite kommen mit; Teile, auf die `<use href="#…">` und `url(#…)` anderswo in
 * der Seite zeigen, hängen hinten dran, auch solche aus einer eigenen Datei
 * (`<use href="/symbole.svg#…">`). */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <dom/dom.h>
#include <nsutils/base64.h>

#include "utils/utils.h"
#include "utils/corestrings.h"
#include "utils/nsurl.h"
#include "utils/nsoption.h"
#include "netsurf/bitmap.h"
#include "netsurf/content.h"
#include "content/hlcache.h"
#include "content/llcache.h"
#include "content/content_protected.h"
#include "content/content_factory.h"
#include "desktop/gui_internal.h"
#include "desktop/bitmap.h"
#include "css/select.h"
#include "image/image_cache.h"
#include "image/svg.h"
#include "html/private.h"
#include "html/object.h"
#include "html/box.h"

#include "nativ.h"

/* netsurf/src/lib.rs */
int ns_svg_masse(const uint8_t *daten, size_t laenge, uint32_t *breite, uint32_t *hoehe);
bool ns_svg_zeichnen(const uint8_t *daten, size_t laenge, uint32_t *ziel, uint32_t breite, uint32_t hoehe, float mass);
/* framebuffer.c-Kopie (build.rs), c/spaet.c */
struct nsfb_s *ns_flaeche_jetzt(void);
bool ns_svg_speicher_knapp(html_content *c);
/* image_cache.c-Kopie */
void ns_bild_platz_fuer(const struct content *c, size_t n);

#ifndef NS_BILD_MAX_BITMAP
#define NS_BILD_MAX_BITMAP (1024u * 1024u)
#endif
/* Mehr Text hat kein Symbol; grössere Zeichnungen bleiben weg */
#define TEXT_MAX (96u * 1024u)
/* so tief dürfen Teile ineinanderstecken (wie kolibri::svg) */
#define TIEFE 24
/* so viele Teile von anderswo in der Seite nimmt ein `<svg>` mit */
#define TEILE 16

struct ns_svg {
	struct content base;
	int b, h;  /* Grösse der Bitmap */
	bool frei; /* nennt keine eigene Grösse */
	float mass; /* Bildpunkte je Punkt der Seite, 0: unbekannt */
	css_color farbe; /* alles in dieser Farbe (Maske), 0: in den eigenen */
};

/* Farbe, in der svg_redraw() malt; gilt nur, während das Bild des
 * Hintergrunds gezeichnet wird (redraw.c-Kopie). Dafür merkt sie
 * ns_maske_an() in ns_maske_hier: Bis zum Bild kommt es nicht immer. */
css_color ns_maske, ns_maske_hier;

/* Vor dem Hintergrund einer Box in der Farbe `c`: Ist ihr Bild eine Maske,
 * bleibt die Fläche leer, und das Bild kommt in dieser Farbe. false: ohne
 * Farbe gibt es nichts zu sehen */
/* `opacity` (0–255) eines Kastens mit `position: absolute` oder `fixed`; sonst
 * 255 */
int ns_schwebt_durchsichtig(const css_computed_style *s);
int ns_schwebt_durchsichtig(const css_computed_style *s)
{
	const uint8_t lage = css_computed_position(s);
	css_fixed d;
	if ((lage != CSS_POSITION_ABSOLUTE && lage != CSS_POSITION_FIXED) || css_computed_opacity(s, &d) != CSS_OPACITY_SET)
		return 255;
	return FIXTOINT(FMUL(d, INTTOFIX(255)));
}

bool ns_maske_an(const css_computed_style *s, css_color *c)
{
	/* (libcss macht aus `avoid` einen anderen Wert als CSS_…_AVOID) */
	const bool an = css_computed_page_break_inside(s) > CSS_PAGE_BREAK_INSIDE_AUTO;
	/* Schleier hinter einem offenen Dialog: `background: #000; opacity: .5` */
	*c = (*c & 0xffffff) | (*c >> 24) * ns_schwebt_durchsichtig(s) / 255 << 24;
	ns_maske_hier = an && *c >> 24 != 0 ? *c | 0xff000000 : 0;
	if (an)
		*c = 0;
	return !an || ns_maske_hier != 0;
}

static struct bitmap *svg_malen(struct content *c)
{
	struct ns_svg *s = (struct ns_svg *)c;
	size_t n;
	const uint8_t *d = content__get_source_data(c, &n);
	struct bitmap *bitmap = d != NULL ? guit->bitmap->create(s->b, s->h, BITMAP_NONE) : NULL;
	void *px;
	if (bitmap == NULL)
		return NULL;
	px = guit->bitmap->get_buffer(bitmap);
	if (px == NULL || guit->bitmap->get_rowstride(bitmap) != (size_t)s->b * 4 || !ns_svg_zeichnen(d, n, px, s->b, s->h, s->mass)) {
		guit->bitmap->destroy(bitmap);
		return NULL;
	}
	for (n = s->farbe != 0 ? (size_t)s->b * s->h : 0; n-- > 0;) {
		const uint32_t a = ((uint32_t *)px)[n] >> 24, f = s->farbe;
		((uint32_t *)px)[n] = a << 24 | (f >> 16 & 255) * a / 255 << 16 | (f >> 8 & 255) * a / 255 << 8 | (f & 255) * a / 255;
	}
	guit->bitmap->set_opaque(bitmap, false);
	bitmap_format_to_client(bitmap, &(bitmap_fmt_t){ .layout = BITMAP_LAYOUT_ARGB8888, .pma = true });
	guit->bitmap->modified(bitmap);
	return bitmap;
}

static bool svg_convert(struct content *c)
{
	struct ns_svg *s = (struct ns_svg *)c;
	size_t n;
	const uint8_t *d = content__get_source_data(c, &n);
	uint32_t b, h;
	const int art = d != NULL ? ns_svg_masse(d, n, &b, &h) : 0;
	if (art == 0) {
		content_broadcast_error(c, NSERROR_UNKNOWN, "Kein SVG");
		return false;
	}
	s->frei = art == 2;
	s->b = c->width = (int)b;
	s->h = c->height = (int)h;
	for (; (int64_t)s->b * s->h > NS_BILD_MAX_BITMAP; s->h -= s->h / 4)
		s->b -= s->b / 4;
	/* So viel belegt es. Kleines wandelte NetSurf sonst gleich um, in der
	 * Grösse seiner `viewBox` und nicht in der auf der Seite. */
	c->size = 4096 + (size_t)s->b * (size_t)s->h * 4;
	image_cache_add(c, NULL, svg_malen);
	content_set_ready(c);
	content_set_done(c);
	content_set_status(c, "");
	return true;
}

static nserror svg_neu(const content_handler *handler, lwc_string *typ, const struct http_parameter *params, llcache_handle *llcache,
		       const char *zeichensatz, bool quirks, struct content **c)
{
	struct content *s = calloc(1, sizeof(struct ns_svg));
	nserror e = s != NULL ? content__init(s, handler, typ, params, llcache, zeichensatz, quirks) : NSERROR_NOMEM;
	if (e != NSERROR_OK)
		free(s);
	else
		*c = s;
	return e;
}

static nserror svg_clone(const struct content *alt, struct content **c)
{
	struct content *s = calloc(1, sizeof(struct ns_svg));
	nserror e = s != NULL ? content__clone(alt, s) : NSERROR_NOMEM;
	if (e == NSERROR_OK && (alt->status == CONTENT_STATUS_READY || alt->status == CONTENT_STATUS_DONE) && !svg_convert(s))
		e = NSERROR_CLONE_FAILED;
	if (e == NSERROR_OK)
		*c = s;
	else if (s != NULL)
		content_destroy(s);
	return e;
}

static bool svg_redraw(struct content *c, struct content_redraw_data *data, const struct rect *clip, const struct redraw_context *ctx)
{
	struct ns_svg *s = (struct ns_svg *)c;
	/* ein Punkt der Bitmap je Punkt des Displays; Riesiges gröber */
	float m = (float)ns_nativ_mass(ns_flaeche_jetzt()) / 4;
	int b, h;
	if (data->width <= 0 || data->height <= 0)
		return true;
	while ((float)data->width * m * (float)data->height * m > (float)NS_BILD_MAX_BITMAP)
		m *= .75f;
	s->mass = m * data->scale;
	b = (int)((float)data->width * m + .99f);
	h = (int)((float)data->height * m + .99f);
	if (b != s->b || h != s->h || ns_maske != s->farbe) {
		struct bitmap *neu;
		s->farbe = ns_maske;
		s->b = b;
		s->h = h;
		/* (reicht der Speicher nicht, bleibt die alte) */
		ns_bild_platz_fuer(c, (size_t)b * (size_t)h * 4);
		neu = svg_malen(c);
		if (neu != NULL)
			image_cache_add(c, neu, svg_malen);
	}
	return image_cache_redraw(c, data, clip, ctx);
}

static const content_handler svg_content_handler = {
	.create = svg_neu,
	.data_complete = svg_convert,
	.destroy = image_cache_destroy,
	.redraw = svg_redraw,
	.clone = svg_clone,
	.get_internal = image_cache_get_internal,
	.type = image_cache_content_type,
	.no_share = false,
};

static const char *svg_types[] = { "image/svg+xml", "image/svg" };
CONTENT_FACTORY_REGISTER_TYPES(svg, svg_types, svg_content_handler);

/* Zahl aus groesse_zahl() (c/css_vorbereitung.c) in Punkten; 0: auto */
static float strecke(int z, int kasten, const css_computed_style *s, const css_unit_ctx *u)
{
	if (z > 1100)
		return FIXTOFLT(css_unit_len2device_px(s, u, INTTOFIX((z - 1100) % 150) / 20, z > 1250 ? CSS_UNIT_REM : CSS_UNIT_EM));
	return z > 700 ? (float)kasten * (float)(z - 700) / 100 : (float)z;
}

/* CSS-Hintergrund im Kasten b × h: Grösse des Bilds nach `background-size`.
 * Ohne Angabe füllt ein SVG ohne eigene Grösse den Kasten, alles andere behält
 * seine. false: nichts zu zeichnen */
bool ns_bild_einpassen(struct hlcache_handle *bild, const css_computed_style *s, const css_unit_ctx *u, int *b, int *h)
{
	const struct content *c = hlcache_handle_get_content(bild);
	const float w = (float)content_get_width(bild), hoch = (float)content_get_height(bild), x = *b / w, y = *h / hoch;
	float kb = 1, kh = 1;
	int32_t art = 0;
	css_computed_order(s, &art);
	if (w <= 0 || hoch <= 0) {
		/* noch ohne Grösse: ein Punkt */
	} else if (art > 1960000) {
		kb = kh = (x < y) == (art == 1960001) ? x : y;
	} else if (art > 0) {
		kb = strecke(art / 1400, *b, s, u) / w;
		kh = strecke(art % 1400, *h, s, u) / hoch;
		kb = kb > 0 ? kb : kh;
		kh = kh > 0 ? kh : kb;
	} else if (c != NULL && c->handler == &svg_content_handler && ((const struct ns_svg *)c)->frei) {
		kb = kh = x < y ? x : y;
	}
	/* mindestens ein Punkt (mit 0 fände das Wiederholen kein Ende), und
	 * höchstens so viel, dass die Rechnung mit Koordinaten passt */
	*b = (int)fminf(fmaxf(w * kb, 1) + .5f, 16000);
	*h = (int)fminf(fmaxf(hoch * kh, 1) + .5f, 16000);
	return art != 1960003;
}

/* `<svg>` in der Seite */

struct text {
	char *d;
	size_t n, platz;
	bool fehler;
	html_content *c;
	dom_node *svg, *teile[TEILE];
	int zahl;
	const char *stueck[4]; /* Teile aus Dateien */
	size_t stueck_n[4];
	int stuecke;
	nsurl *wartet; /* auf diese Datei */
};

/* c/spaet.c */
bool ns_spaet_merken(html_content *c, struct box *box, nsurl *url, content_type typen);
void ns_spaet_da(html_content *c, nsurl *url);

/* Dateien mit Symbolen, je Seite */
static struct sammlung {
	struct sammlung *naechste;
	html_content *c;
	nsurl *url;
	llcache_handle *h; /* NULL: gibt es nicht */
	bool da;
} *sammlungen;

/* Gab es eine Regel mit `fill` oder `stroke` (c/css_vorbereitung.c)? */
#include "ns_raster.h" /* `width: max-content` ist hier `auto` */
extern bool ns_css_svg;
extern bool ns_stil_allein; /* css_select.c (build.rs) */

/* s[0..n), wie es ist; NULL: kein Platz */
static char *roh(struct text *t, const char *s, size_t n)
{
	if (t->n + n > t->platz) {
		const size_t platz = (t->n + n) * 2;
		char *d = platz <= 2 * TEXT_MAX ? realloc(t->d, platz) : NULL;
		if (d == NULL) {
			t->fehler = true;
			return NULL;
		}
		t->d = d;
		t->platz = platz;
	}
	t->n += n;
	return memcpy(t->d + t->n - n, s, n);
}

/* `vor`, `s`, `nach`; Zeichen, die in einem Wert stören, braucht keine
 * Zeichnung */
static void dazu(struct text *t, const char *vor, const char *s, const char *nach)
{
	char *z;
	roh(t, vor, strlen(vor));
	for (z = roh(t, s, strlen(s)); z != NULL && *s != 0; s++, z++)
		*z = *s == '"' ? '\'' : *s == '<' || *s == '&' ? ' ' : *s;
	roh(t, nach, strlen(nach));
}

static nserror sammlung_ereignis(llcache_handle *h, const llcache_event *e, void *pw)
{
	struct sammlung *s = pw;
	if (e->type == LLCACHE_EVENT_ERROR) {
		llcache_handle_abort(h);
		llcache_handle_release(h);
		s->h = NULL;
	} else if (e->type != LLCACHE_EVENT_DONE) {
		return NSERROR_OK;
	}
	s->da = true;
	ns_spaet_da(s->c, s->url);
	return NSERROR_OK;
}

/* Die Seite geht zu (c/spaet.c) */
void ns_sammlungen_weg(html_content *c);
void ns_sammlungen_weg(html_content *c)
{
	struct sammlung **z = &sammlungen, *s;
	while ((s = *z) != NULL) {
		if (s->c != c) {
			z = &s->naechste;
			continue;
		}
		*z = s->naechste;
		if (s->h != NULL) {
			llcache_handle_abort(s->h);
			llcache_handle_release(s->h);
		}
		nsurl_unref(s->url);
		free(s);
	}
}

/* Das Element mit der id `name` in d[0..n); NULL: keines */
static const char *mit_id(const char *d, size_t n, const char *name, size_t *laenge)
{
	const size_t m = strlen(name);
	const char *const ende = d + n, *p, *q;
	size_t k;
	int tiefe = 0;
	for (p = d + 1; p + m + 5 < ende; p++)
		if (*p == 'i' && p[1] == 'd' && p[2] == '=' && (p[3] == '"' || p[3] == '\'') && (unsigned char)p[-1] <= ' ' &&
		    memcmp(p + 4, name, m) == 0 && p[4 + m] == p[3])
			break;
	if (p + m + 5 >= ende)
		return NULL;
	while (p > d && *p != '<')
		p--;
	k = strcspn(p, " \t\r\n");
	for (q = p; q + k + 1 < ende; q++) {
		const bool zu = q[1] == '/';
		const char *e = *q == '<' ? memchr(q, '>', (size_t)(ende - q)) : NULL;
		if (e == NULL)
			continue;
		if (memcmp(q + 1 + zu, p + 1, k - 1) == 0 && strchr(" \t\r\n/>", q[k + zu]) != NULL)
			tiefe += zu ? -1 : e[-1] != '/';
		if (tiefe <= 0) {
			*laenge = (size_t)(e + 1 - p);
			return p;
		}
		q = e;
	}
	return NULL;
}

/* `<use href="datei.svg#name">`: das Teil daraus. Ist die Datei noch nicht da,
 * kommt das `<svg>` später noch einmal an die Reihe */
static void aus_datei(struct text *t, const char *w, const char *name)
{
	nsurl *voll, *url = NULL;
	struct sammlung *s = sammlungen;
	size_t n;
	const char *d;
	if (nsurl_join(t->c->base_url, w, &voll) != NSERROR_OK)
		return;
	if (nsurl_defragment(voll, &url) == NSERROR_OK) {
		while (s != NULL && (s->c != t->c || !nsurl_compare(s->url, url, NSURL_COMPLETE)))
			s = s->naechste;
		if (s == NULL && (s = calloc(1, sizeof *s)) != NULL) {
			s->c = t->c;
			s->url = nsurl_ref(url);
			s->naechste = sammlungen;
			sammlungen = s;
			s->da = llcache_handle_retrieve(url, LLCACHE_RETRIEVE_NO_ERROR_PAGES, content_get_url(&t->c->base), NULL,
							sammlung_ereignis, s, &s->h) != NSERROR_OK;
		}
		if (s != NULL && !s->da)
			t->wartet = s->url;
		else if (s != NULL && s->h != NULL && t->stuecke < 4 &&
			 (d = (const char *)llcache_handle_get_source_data(s->h, &n)) != NULL &&
			 (d = mit_id(d, n, name, &t->stueck_n[t->stuecke])) != NULL)
			t->stueck[t->stuecke++] = d;
		nsurl_unref(url);
	}
	nsurl_unref(voll);
}

/* `url(#name)`, in `href` auch `#name`: Steht das Teil nicht in diesem
 * `<svg>`? (Farben beginnen auch mit `#`: libdom suchte für jede die ganze
 * Seite ab.) */
static void verweis(struct text *t, const char *attribut, const char *w)
{
	const char *u = strstr(w, "url(");
	dom_string *name;
	dom_node *ziel = NULL, *p, *q;
	int i;
	if (u != NULL)
		w = u + 4;
	else if (strstr(attribut, "href") == NULL)
		return;
	w += *w == '"' || *w == '\'';
	if (*w != '#' || t->zahl == TEILE || dom_string_create((const uint8_t *)w + 1, strcspn(w + 1, "\"')"), &name) != DOM_NO_ERR)
		return;
	dom_document_get_element_by_id(t->c->document, name, (dom_element **)&ziel);
	dom_string_unref(name);
	if (ziel == NULL)
		return;
	for (p = dom_node_ref(ziel); p != NULL && p != t->svg; p = q) {
		if (dom_node_get_parent_node(p, &q) != DOM_NO_ERR)
			q = NULL;
		dom_node_unref(p);
	}
	for (i = 0; i < t->zahl && t->teile[i] != ziel; i++)
		;
	if (p == NULL && i == t->zahl) {
		t->teile[t->zahl++] = ziel;
		return;
	}
	if (p != NULL)
		dom_node_unref(p);
	dom_node_unref(ziel);
}

/* `fill`, `stroke` … aus den Regeln der Seite: die Hilfseigenschaft `quotes` */
static const char *aus_regeln(const css_computed_style *style)
{
	lwc_string **w = NULL;
	return css_computed_quotes(style, &w) == CSS_QUOTES_STRING && w != NULL && *w != NULL ? lwc_string_data(*w) : "";
}

/* Element `n` mit allem darin. Was aus den Regeln der Seite kommt, steht im
 * Attribut `css`; `style`: fertiger Stil des `<svg>`, `gross`: sein `scale()` */
static void element(struct text *t, dom_node *n, const css_computed_style *style, int tiefe, const char *gross)
{
	dom_string *name = NULL, *w = NULL;
	dom_namednodemap *m = NULL;
	dom_node *k = NULL, *q;
	dom_ulong l = 0, i;
	if (tiefe > TIEFE || t->fehler || dom_node_get_node_name(n, &name) != DOM_NO_ERR || name == NULL)
		return;
	dazu(t, "<", dom_string_data(name), "");
	if (style != NULL) {
		char farbe[24];
		css_color f;
		css_computed_color(style, &f);
		snprintf(farbe, sizeof farbe, "%06lx;", (unsigned long)f & 0xffffff);
		dazu(t, " css=\"color:#", farbe, "");
		dazu(t, "", aus_regeln(style), "\"");
	} else if (ns_css_svg) {
		nscss_select_ctx wahl = { .ctx = t->c->select_ctx, .base_url = t->c->base_url, .universal = t->c->universal };
		css_select_results *r;
		ns_stil_allein = true;
		r = nscss_get_style(&wahl, n, &t->c->media, &t->c->unit_len_ctx, NULL);
		ns_stil_allein = false;
		if (r != NULL) {
			dazu(t, " css=\"", aus_regeln(r->styles[CSS_PSEUDO_ELEMENT_NONE]), "\"");
			css_select_results_destroy(r);
		}
	}
	if (dom_node_get_attributes(n, &m) == DOM_NO_ERR && m != NULL)
		dom_namednodemap_get_length(m, &l);
	for (i = 0; i < l; i++) {
		dom_attr *at = NULL;
		dom_string *an = NULL;
		if (dom_namednodemap_item(m, i, (dom_node **)&at) != DOM_NO_ERR || at == NULL)
			continue;
		dom_attr_get_name(at, &an);
		dom_attr_get_value(at, &w);
		if (an != NULL && w != NULL) {
			const char *wert = dom_string_data(w), *r = strchr(wert, '#');
			const bool datei = r > wert && (*dom_string_data(name) | 32) == 'u' && strstr(dom_string_data(an), "href") != NULL;
			if (datei) {
				aus_datei(t, wert, r + 1);
				wert = r;
			}
			dazu(t, " ", dom_string_data(an), "=\"");
			dazu(t, "", wert, "\"");
			/* (`<a href="#…">` führt zu einer Stelle der Seite) */
			if (!datei && (*dom_string_data(name) | 32) != 'a')
				verweis(t, dom_string_data(an), dom_string_data(w));
		}
		dom_string_unref(an);
		dom_string_unref(w);
		w = NULL;
		dom_node_unref(at);
	}
	dom_namednodemap_unref(m);
	dazu(t, ">", "", "");
	if (gross[0] != 0)
		dazu(t, "<g transform=\"", gross, "\">");
	dom_node_get_first_child(n, &k);
	for (; k != NULL; k = q) {
		dom_node_type art = DOM_ELEMENT_NODE;
		dom_node_get_node_type(k, &art);
		if (art == DOM_ELEMENT_NODE) {
			element(t, k, NULL, tiefe + 1, "");
		} else if (dom_string_caseless_lwc_isequal(name, corestring_lwc_style) &&
			   dom_node_get_node_value(k, &w) == DOM_NO_ERR && w != NULL) {
			dazu(t, "", dom_string_data(w), "");
			dom_string_unref(w);
			w = NULL;
		}
		if (dom_node_get_next_sibling(k, &q) != DOM_NO_ERR)
			q = NULL;
		dom_node_unref(k);
	}
	if (style == NULL)
		dazu(t, "</", dom_string_data(name), ">");
	dom_string_unref(name);
}

bool ns_ist_svg(dom_node *n)
{
	dom_string *name = NULL;
	bool ja;
	if (dom_node_get_node_name(n, &name) != DOM_NO_ERR || name == NULL)
		return false;
	ja = dom_string_byte_length(name) == 3 && strncasecmp(dom_string_data(name), "svg", 3) == 0;
	dom_string_unref(name);
	return ja;
}

/* Aus der Kopie von box_special.c, für jedes Element, das NetSurf nicht kennt */
bool ns_svg_in_seite(dom_node *n, html_content *c, struct box *box, bool *kinder)
{
	static const char vorne[] = "data:image/svg+xml;base64,";
	struct text t = { .c = c, .svg = n };
	uint8_t *b64 = NULL;
	size_t b64_n = 0;
	css_fixed b = 1, h = 1;
	css_unit be, he;
	bool fest, ok = true;
	nsurl *url;
	const char *mass;
	char gross[40] = "";
	int i;
	if (!ns_ist_svg(n) || box->style == NULL || ns_computed_display(box->style, false) == CSS_DISPLAY_NONE)
		return true;
	*kinder = false;
	box->flags |= IS_REPLACED;
	fest = css_computed_width(box->style, &b, &be) == CSS_WIDTH_SET && be != CSS_UNIT_PCT;
	fest = css_computed_height(box->style, &h, &he) == CSS_HEIGHT_SET && he != CSS_UNIT_PCT && fest;
	if (fest)
		box->flags |= REPLACE_DIM;
	/* Sammlungen für `<use>` haben keine Fläche */
	if ((fest && (b == 0 || h == 0)) || !nsoption_bool(foreground_images))
		return true;
	if (ns_svg_speicher_knapp(c)) {
		url = content_get_url(&c->base);
		ok = ns_spaet_merken(c, box, url, CONTENT_NONE);
		ns_spaet_da(c, url);
		return ok;
	}
	mass = strstr(aus_regeln(box->style), "transform:scale(");
	if (mass != NULL)
		snprintf(gross, sizeof gross, "%.*s)", (int)strcspn(mass + 10, ")"), mass + 10);
	element(&t, n, box->style, 0, gross);
	dazu(&t, gross[0] != 0 ? "</g><defs>" : "<defs>", "", "");
	for (i = 0; i < t.zahl; i++) {
		element(&t, t.teile[i], NULL, 1, "");
		dom_node_unref(t.teile[i]);
	}
	for (i = 0; i < t.stuecke; i++)
		roh(&t, t.stueck[i], t.stueck_n[i]);
	dazu(&t, "</defs></svg>", "", "");
	if (t.wartet != NULL)
		ok = ns_spaet_merken(c, box, t.wartet, CONTENT_NONE);
	else if (!t.fehler && nsu_base64_encode_alloc((const uint8_t *)t.d, t.n, &b64, &b64_n) == NSUERROR_OK) {
		char *adresse = realloc(t.d, sizeof vorne + b64_n);
		if (adresse != NULL) {
			t.d = adresse;
			memcpy(adresse, vorne, sizeof vorne - 1);
			memcpy(adresse + sizeof vorne - 1, b64, b64_n);
			adresse[sizeof vorne - 1 + b64_n] = 0;
			if (nsurl_create(adresse, &url) == NSERROR_OK) {
				ok = html_fetch_object(c, url, box, CONTENT_IMAGE, false);
				nsurl_unref(url);
			}
		}
	}
	free(b64);
	free(t.d);
	return ok;
}
