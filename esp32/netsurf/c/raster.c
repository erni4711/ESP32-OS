/* ESP32-OS, Browser: `gap` und `display: grid` im Flex-Layout.
 *
 * libcss 0.9 kennt beides nicht. c/css_vorbereitung.c legt es in
 * Eigenschaften ab, die libcss rechnet und NetSurf sonst nicht liest; so gilt
 * die Kaskade auch dafür (eine spätere Regel in @media ersetzt die Spalten):
 *
 *   gap                    outline-width; outline-style solid: auch zwischen
 *                          den Zeilen, dotted: nur zwischen den Spalten
 *   row-gap                vertical-align
 *   display: grid          table-layout: fixed
 *   grid-template-columns  counter-reset, Masse in Hundertsteln:
 *                          „px 20000 fr 100“, „fill 1 px 18000“,
 *                          „px 130000 min 0 au 0“ (minmax: höchstens, mindestens)
 *   grid-auto-flow: column column-fill: auto
 *                          „l-name 0“ davor: Name der Linie
 *   grid-column            counter-increment: „ab 2 breit 3“, „ab 1 bis -1“,
 *                          „s-name 1“, „v-anfang 1 w-ende 1“
 *   grid-area: name        counter-increment: „x-name 1“
 *   grid-row               clip: rect(ab, bis, Spanne, 0)
 *   grid-template-rows     break-inside: die Zeile mit `fr` (ns_zeile_fr)
 *   grid-template-areas    content
 *   aspect-ratio           z-index ab 1900000 (ns_verhaeltnis)
 *   z-index ab 0           stroke-opacity (ns_ebene)
 *   pointer-events: none   fill-opacity: 0 (ns_verdeckt)
 *   justify-items: center  column-span: all
 *   justify-self           outline-color (ns_raster_selbst)
 *
 * Gebraucht von den Kopien von content/handlers/html/layout.c und
 * layout_flex.c (build.rs). Zeilen sind so hoch wie ihr Inhalt;
 * `grid-template-rows` kennt es nicht. */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include <dom/dom.h>

#include "utils/errors.h"
#include "utils/utils.h"
#include "css/utils.h"
#include "html/private.h"
#include "html/box.h"
#include "html/box_inspect.h"
#include "html/layout_internal.h"

#include "ns_raster.h"

#define SPALTEN 24

bool ns_ist_raster(const struct box *b)
{
	return b->style != NULL && (b->type == BOX_FLEX || b->type == BOX_INLINE_FLEX) &&
	       css_computed_table_layout(b->style) == CSS_TABLE_LAYOUT_FIXED && lh__flex_main_is_horizontal(b);
}

/* Spaltenvorgabe des Rasters, NULL: keine */
static const css_computed_counter *vorgabe(const struct box *flex)
{
	const css_computed_counter *t = NULL;
	return css_computed_counter_reset(flex->style, &t) == CSS_COUNTER_RESET_NAMED ? t : NULL;
}

bool ns_nebeneinander(const struct box *b)
{
	return lh__box_is_flex_container(b) && lh__flex_main_is_horizontal(b) &&
	       !(ns_ist_raster(b) && vorgabe(b) == NULL && css_computed_column_fill(b->style) != CSS_COLUMN_FILL_AUTO);
}

int ns_abstand(const struct box *flex, const css_unit_ctx *u, bool zeilen)
{
	css_fixed l = 0;
	css_unit e = CSS_UNIT_PX;
	uint8_t art = css_computed_outline_style(flex->style);
	int p;
	if (!zeilen || css_computed_vertical_align(flex->style, &l, &e) != CSS_VERTICAL_ALIGN_SET) {
		if (art == CSS_OUTLINE_STYLE_NONE || (zeilen && art != CSS_OUTLINE_STYLE_SOLID))
			return 0;
		css_computed_outline_width(flex->style, &l, &e);
	}
	if (e == CSS_UNIT_PCT)
		return 0;
	p = FIXTOINT(css_unit_len2device_px(flex->style, u, l, e));
	return p > 0 ? p : 0;
}

int ns_prozent(css_fixed a, int b, bool punkte)
{
	if (a < NS_GEMISCHT)
		return (int)(((int64_t)a * b / 100) >> 10);
	return (int)(((int64_t)((a & 0x1FFFF) - 65536) * b / 100 + (punkte ? ((a >> 17) - 8192) * 64 : 0)) >> 8);
}

/* Steht `height: 50%` für eine Zahl? Nicht, wenn die Höhe darum herum vom
 * Inhalt abhängt; dann gilt sie als `auto` (Fotos auf adac.de) */
static bool prozent_fest(const struct box *b)
{
	uint8_t art = css_computed_position(b->style);
	css_fixed l = 0, z = 0;
	css_unit e = CSS_UNIT_PX;
	if (art == CSS_POSITION_ABSOLUTE || art == CSS_POSITION_FIXED)
		return true;
	for (b = b->parent; b != NULL; b = b->parent) {
		if (b->style == NULL)
			continue;
		if (css_computed_height(b->style, &l, &e) != CSS_HEIGHT_SET)
			return css_computed_z_index(b->style, &z) == CSS_Z_INDEX_SET && FIXTOINT(z) > 1900000;
		if (e != CSS_UNIT_PCT)
			break;
	}
	return true;
}

int ns_verhaeltnis_zahl(const struct box *b)
{
	css_fixed l = 0;
	css_unit e = CSS_UNIT_PX;
	int32_t z = 0;
	if (b->style == NULL || css_computed_z_index(b->style, &z) != CSS_Z_INDEX_SET)
		return 0;
	if (css_computed_height(b->style, &l, &e) == CSS_HEIGHT_SET && (e != CSS_UNIT_PCT || prozent_fest(b)))
		return 0;
	return max(FIXTOINT(z) - 1900000, 0);
}

int ns_verhaeltnis(const struct box *b, int hoehe)
{
	int h = ns_verhaeltnis_zahl(b);
	if (h == 0 || b->width == AUTO)
		return hoehe;
	h = (int)((int64_t)b->width * h / 1000);
	return h > hoehe || css_computed_overflow_y(b->style) != CSS_OVERFLOW_VISIBLE ? h : hoehe;
}

/* `z-index`: ab 1 liegt der Kasten über allem, was in der Ebene seines
 * Vorfahren danach kommt; 0: Was darin liegt, bleibt unter sich; -1: keine
 * eigene Ebene. Der Wert vererbt sich hier, darum der Blick zum Vorfahren.
 * Beschnittenes bleibt unter sich, sonst fehlten ihm die runden Ecken. */
int ns_ebene(const struct box *b)
{
	const struct box *e = b->parent;
	css_fixed z = 0, v = 0;
	if (e == NULL)
		return 0;
	if (b->style == NULL || (b->type != BOX_BLOCK && b->type != BOX_INLINE_BLOCK && b->type != BOX_FLEX && b->type != BOX_INLINE_FLEX && b->type != BOX_TABLE))
		return -1;
	while (e->style == NULL && e->parent != NULL)
		e = e->parent;
	if (e->style != NULL)
		css_computed_stroke_opacity(e->style, &v);
	css_computed_stroke_opacity(b->style, &z);
	/* (in Rastern und Zeilen auch ohne `position`) */
	if (z != v && z > INTTOFIX(1) && (b->parent->type == BOX_FLEX || b->parent->type == BOX_INLINE_FLEX || css_computed_position(b->style) != CSS_POSITION_STATIC))
		return FIXTOINT(z) - 2;
	return css_computed_overflow_x(b->style) != CSS_OVERFLOW_VISIBLE || css_computed_overflow_y(b->style) != CSS_OVERFLOW_VISIBLE ? 0 : -1;
}

/* Ebene von `b` in der, die sein Vorfahr `bis` aufmacht */
static int stufe(const struct box *b, const struct box *bis)
{
	int z = 0, e;
	for (; b != bis; b = b->parent)
		if ((e = ns_ebene(b)) >= 0)
			z = e;
	return z;
}

/* Bekommt `b` den Tipp nicht, der schon `oben` traf? */
bool ns_verdeckt(const struct box *b, const struct box *oben)
{
	const struct box *e, *p;
	css_fixed d = 0;
	for (e = b; e->style == NULL && e->parent != NULL; e = e->parent)
		; /* Zeilen haben keinen eigenen Stil */
	if (e->style != NULL && css_computed_fill_opacity(e->style, &d) == CSS_FILL_OPACITY_SET && d == 0)
		return true;
	for (e = oben; e != NULL; e = e->parent) {
		if (ns_ebene(e) < 0)
			continue;
		for (p = b; p != NULL && p != e; p = p->parent)
			;
		if (p != NULL)
			return stufe(b, e) < stufe(oben, e);
	}
	return false;
}

int ns_inhalt_min(const struct box *b)
{
	css_fixed l = 0;
	css_unit e = CSS_UNIT_PX;
	/* `min-width` und beschnittener Inhalt heben die Grenze auf. libcss meldet
	 * auch `auto` als 0; eine 0 der Seite kommt darum als Bruchteil an
	 * (c/css_vorbereitung.c). */
	if (b->style != NULL && ((css_computed_min_width(b->style, &l, &e) == CSS_MIN_WIDTH_SET && l != 0) ||
				 (css_computed_overflow_x(b->style) != CSS_OVERFLOW_VISIBLE && (b->gadget == NULL || b->children == NULL))))
		return 0; /* (Knöpfe beschneidet res/default.css) */
	return b->min_width;
}

bool ns_raster_mitte(const struct box *flex)
{
	return css_computed_column_span(flex->style) == CSS_COLUMN_SPAN_ALL ||
	       (vorgabe(flex) == NULL && css_computed_justify_content(flex->style) == CSS_JUSTIFY_CONTENT_CENTER);
}

int ns_raster_selbst(const struct box *b)
{
	css_color c = 0;
	return css_computed_outline_color(b->style, &c) == CSS_OUTLINE_COLOR_COLOR ? (int)(c & 7) : 0;
}

static bool heisst(const css_computed_counter *z, const char *name)
{
	size_t n = strlen(name);
	return z->name != NULL && lwc_string_length(z->name) == n && memcmp(lwc_string_data(z->name), name, n) == 0;
}

/* festes Mass einer Spur in Punkten */
static int punkte(const struct box *flex, const css_unit_ctx *u, const css_computed_counter *z, int breite)
{
	static const struct {
		const char *name;
		css_unit e;
	} einheit[] = { { "px", CSS_UNIT_PX }, { "rem", CSS_UNIT_REM }, { "em", CSS_UNIT_EM }, { "vw", CSS_UNIT_VW }, { "vh", CSS_UNIT_VH } };
	size_t i;
	int p = 0;
	if (heisst(z, "pct"))
		p = FIXTOINT(z->value) * breite / 10000;
	for (i = 0; i < sizeof einheit / sizeof einheit[0]; i++)
		if (heisst(z, einheit[i].name))
			p = FIXTOINT(css_unit_len2device_px(flex->style, u, z->value / 100, einheit[i].e));
	if (z[1].name != NULL && heisst(&z[1], "ab")) /* „50% - 8px“ */
		p -= FIXTOINT(z[1].value);
	return p > 0 ? p : 0;
}

/* Bereich `name` aus `grid-template-areas`: erste und letzte Spalte, erste und
 * letzte Zeile (ab 1); ohne Namen die Grösse der ganzen Vorlage */
static bool bereich(const struct box *flex, const char *name, size_t n, int r[4])
{
	const css_computed_content_item *c;
	int y = 0;
	bool gefunden = false;
	r[0] = r[1] = r[2] = r[3] = 0;
	if (css_computed_content(flex->style, &c) != CSS_CONTENT_SET)
		return false;
	for (; c->type == CSS_COMPUTED_CONTENT_STRING; c++) {
		const char *s = lwc_string_data(c->data.string), *ende = s + lwc_string_length(c->data.string);
		int x = 0;
		y++;
		while (s < ende) {
			const char *a = s;
			/* „. .kopf. .“: Punkte trennen auch ohne Leerzeichen */
			while (s < ende && *s == '.')
				s++;
			while (s == a || a[0] != '.') {
				if (s >= ende || *s == ' ' || *s == '\t' || *s == '\n' || *s == '.')
					break;
				s++;
			}
			if (s == a) {
				s++;
				continue;
			}
			x++;
			if (name != NULL && ((size_t)(s - a) != n || memcmp(a, name, n) != 0))
				continue;
			r[0] = gefunden && name != NULL ? min(r[0], x) : name != NULL ? x : 1;
			r[1] = max(r[1], x);
			r[2] = gefunden ? r[2] : y;
			r[3] = y;
			gefunden = true;
		}
	}
	return gefunden;
}

/* Benannte Linie der Spalten: `name` + `zusatz`; 0: gibt es nicht */
static int linie(const struct box *flex, const char *name, size_t n, const char *zusatz)
{
	const css_computed_counter *t = vorgabe(flex);
	const size_t zn = strlen(zusatz);
	int pos = 1, r[4];
	for (; t != NULL && t->name != NULL; t++) {
		const char *s = lwc_string_data(t->name);
		if (s[0] != 'l' || s[1] != '-')
			pos += heisst(t, "min") ? -1 : !heisst(t, "ab"); /* nach „min“ das kleinste Mass */
		else if (lwc_string_length(t->name) == n + zn + 2 && memcmp(s + 2, name, n) == 0 && memcmp(s + 2 + n, zusatz, zn) == 0)
			return pos;
	}
	/* `kopf-start`, `kopf-end` am Bereich `kopf` */
	if (n > 6 && memcmp(name + n - 6, "-start", 6) == 0 && bereich(flex, name, n - 6, r))
		return r[0];
	if (n > 4 && memcmp(name + n - 4, "-end", 4) == 0 && bereich(flex, name, n - 4, r))
		return r[1] + 1;
	return 0;
}

struct lage {
	int x, breit, y, hoch; /* Spalte und Zeile ab 1, 0: die nächste freie */
};

/* Letzte Zeile, die ein Kind nennt: So viele sind es wohl, wenn eines von
 * hinten zählt (`grid-row: 2 / -2`, dw.com), denn `grid-template-rows` fehlt */
static int letzte_zeile(const struct box *flex)
{
	const struct box *b;
	css_computed_clip_rect c;
	int z = 0;
	for (b = flex->children; b != NULL; b = b->next) {
		if (b->style == NULL || lh__box_is_absolute(b) || css_computed_clip(b->style, &c) != CSS_CLIP_RECT)
			continue;
		if (FIXTOINT(c.top) > 0)
			z = max(z, FIXTOINT(c.top) + max(FIXTOINT(c.bottom), 1) - 1);
		z = max(z, FIXTOINT(c.right) - 1);
	}
	return min(z, 100);
}

/* Zeile (ab 0), die bei einem Kind über die Zeilen ab..ab+hoch-1 bekommt, was
 * fehlt; -1: alle gleich viel */
int ns_zeile_fr(const struct box *flex, int ab, int hoch)
{
	int z = -1;
	css_fixed w = 0;
	css_unit u = CSS_UNIT_PX;
	switch (css_computed_break_inside(flex->style)) {
	case CSS_BREAK_INSIDE_AVOID:
		z = 0;
		break;
	case CSS_BREAK_INSIDE_AVOID_PAGE:
		z = 1;
		break;
	case CSS_BREAK_INSIDE_AVOID_COLUMN:
		z = ab + hoch - 1;
		break;
	default:
		/* die dritte; mit runden Ecken heisst es etwas anderes */
		if (css_computed_page_break_before(flex->style) == CSS_PAGE_BREAK_BEFORE_RIGHT &&
		    css_computed_column_width(flex->style, &w, &u) != CSS_COLUMN_WIDTH_SET)
			z = 2;
		break;
	}
	return z >= ab && z < ab + hoch ? z : -1;
}

/* `grid-column`, `grid-row` und `grid-area` eines Kinds */
static struct lage lage(const struct box *flex, const struct box *b, int n)
{
	const css_computed_counter *t = NULL;
	css_computed_clip_rect c;
	struct lage l = { 0, 1, 0, 1 };
	int bis = 0, r[4];
	if (b->style == NULL)
		return l;
	if (css_computed_clip(b->style, &c) == CSS_CLIP_RECT) {
		int ende = FIXTOINT(c.right);
		l.y = FIXTOINT(c.top);
		bereich(flex, NULL, 0, r);
		if (r[3] == 0 && (l.y < 0 || ende < 0))
			r[3] = letzte_zeile(flex);
		l.y = max(l.y < 0 ? l.y + r[3] + 2 : l.y, 0);
		ende = ende < 0 ? ende + r[3] + 2 : ende;
		if (l.y == 0 && ende > 0) /* `span 2 / 4` */
			l.y = max(ende - max(FIXTOINT(c.bottom), 1), 0);
		l.hoch = min(max(l.y > 0 && ende > l.y ? ende - l.y : FIXTOINT(c.bottom), 1), 100);
	}
	if (css_computed_counter_increment(b->style, &t) != CSS_COUNTER_INCREMENT_NAMED || t == NULL)
		return l;
	for (; t->name != NULL; t++) {
		const char *s = lwc_string_data(t->name);
		const size_t sn = lwc_string_length(t->name);
		int w = FIXTOINT(t->value);
		if (sn > 2 && s[1] == '-') {
			/* c/css_vorbereitung.c, linie() */
			if (bereich(flex, s + 2, sn - 2, r) && (s[0] == 'x' || s[0] == 's')) {
				l.x = r[0];
				bis = r[1] + 1;
				if (s[0] == 'x') {
					l.y = r[2];
					l.hoch = r[3] - r[2] + 1;
				}
			} else if (s[0] == 'x' || s[0] == 's') {
				l.x = linie(flex, s + 2, sn - 2, "-start");
				bis = linie(flex, s + 2, sn - 2, "-end");
			} else if (s[0] == 'v') {
				l.x = linie(flex, s + 2, sn - 2, "");
			} else {
				bis = linie(flex, s + 2, sn - 2, "");
			}
			continue;
		}
		if (heisst(t, "breit"))
			l.breit = w;
		else if (w < 0) /* Linien von rechts: −1 ist die letzte */
			w += n + 2;
		if (heisst(t, "ab"))
			l.x = w;
		else if (heisst(t, "bis"))
			bis = w;
	}
	if (l.x == 0 && bis > 0 && l.breit > 0) /* `span 3 / -1` */
		l.x = max(bis - l.breit, 1);
	if (l.x < 0 || l.x > n)
		l.x = 0;
	if (bis > 0)
		l.breit = l.x > 0 ? bis - l.x : 1;
	l.breit = max(min(l.breit, n - (l.x > 0 ? l.x - 1 : 0)), 1);
	return l;
}

enum { FEST, ANTEIL, INHALT };
struct spalte {
	int art, wert, min, x, breite;
	int unten; /* minmax: kleinstes Mass, -1: nach Inhalt */
	bool weich;
};

/* `minmax(auto, 1300px)`: Reicht der Platz nicht, teilen ihn sich diese
 * Spalten zu gleichen Teilen, keine über ihr Mass */
static void hoechstens(struct spalte *s, int n, int rest)
{
	int k, offen = 0, summe = 0;
	bool weiter = true;
	for (k = 0; k < n; k++) {
		if (s[k].weich) {
			summe += s[k].wert;
			offen++;
		} else {
			rest -= s[k].art == FEST ? s[k].wert : s[k].min;
		}
	}
	if (summe <= rest)
		return;
	rest = max(rest, 0);
	while (weiter) {
		weiter = false;
		for (k = 0; k < n; k++) {
			if (s[k].weich && s[k].wert <= rest / offen) {
				s[k].weich = false;
				rest -= s[k].wert;
				offen--;
				weiter = true;
			}
		}
	}
	for (k = 0; k < n; k++)
		if (s[k].weich)
			/* nach Inhalt höchstens so breit wie der Platz: ns_inhalt_min schätzt */
			s[k].wert = min(s[k].wert, max(rest / offen, s[k].unten < 0 ? min(s[k].min, rest) : s[k].unten));
}

int ns_raster(const struct box *flex, const css_unit_ctx *u, int breite, struct ns_zelle *z)
{
	struct spalte s[SPALTEN];
	const css_computed_counter *t = vorgabe(flex);
	const struct box *b;
	int abstand = ns_abstand(flex, u, false), kinder = 0, n = 0, frei = 0, k;
	int rest, inhalt = 0, inhalt_n = 0, anteile = 0, summe = 0, x = 0;
	int zeile = 0, zeilen, tiefste = 0, r[4];
	uint32_t *belegt; /* je Zeile ein Bit je Spalte */
	size_t i;

	memset(s, 0, sizeof s);
	for (b = flex->children; b != NULL; b = b->next)
		kinder += !lh__box_is_absolute(b);
	if (t == NULL && bereich(flex, NULL, 0, r)) {
		/* nur Bereiche */
	} else if (t == NULL) {
		/* ohne Vorgabe: untereinander, oder alle in einer Zeile */
		bool quer = css_computed_column_fill(flex->style) == CSS_COLUMN_FILL_AUTO;
		n = quer ? kinder : 1;
		n = n < 1 ? 1 : n > SPALTEN ? SPALTEN : n;
		for (k = 0; k < n; k++) {
			s[k].art = quer ? INHALT : ANTEIL;
			s[k].wert = quer ? 0 : 100;
		}
	} else if (heisst(t, "fill") || heisst(t, "fit")) {
		/* so viele, wie mit der Mindestbreite passen */
		int l = t[1].name != NULL ? punkte(flex, u, &t[1], breite) : 0;
		n = l > 0 ? (breite + abstand) / (l + abstand) : 1;
		if (heisst(t, "fit") && n > kinder)
			n = kinder;
		n = n < 1 ? 1 : n > SPALTEN ? SPALTEN : n;
		for (k = 0; k < n; k++) {
			s[k].art = t->value > 0 ? ANTEIL : FEST;
			s[k].wert = t->value > 0 ? 100 : l;
		}
	} else {
		for (; t->name != NULL && n < SPALTEN; t++, n++) {
			if (lwc_string_data(t->name)[0] == 'l' || heisst(t, "ab")) { /* Name einer Linie */
				n--;
				continue;
			}
			if (heisst(t, "min") && t[1].name != NULL) {
				n--;
				t++;
				if (n >= 0) {
					s[n].weich = true;
					s[n].unten = heisst(t, "au") ? -1 : punkte(flex, u, t, breite);
					/* `minmax(250px, 25%)`: Das kleinste Mass geht vor */
					if (s[n].art == FEST && s[n].wert < s[n].unten)
						s[n].wert = s[n].unten;
				}
				continue;
			}
			s[n].art = heisst(t, "fr") ? ANTEIL : heisst(t, "au") ? INHALT : FEST;
			s[n].wert = s[n].art == ANTEIL ? FIXTOINT(t->value) : s[n].art == FEST ? punkte(flex, u, t, breite) : 0;
		}
	}

	bereich(flex, NULL, 0, r);
	for (; n < r[1] && n < SPALTEN; n++)
		s[n].art = INHALT;
	n = max(n, 1);
	/* genug, auch wenn jedes Kind eigene Zeilen braucht */
	for (zeilen = 200, b = flex->children; b != NULL; b = b->next)
		zeilen += lh__box_is_absolute(b) ? 0 : lage(flex, b, n).hoch + 1;
	belegt = calloc((size_t)zeilen, sizeof *belegt);
	if (belegt == NULL)
		return -1;

	/* zuerst, was eine Zeile nennt, dann der Rest der Reihe nach */
	for (k = 0; k < 2; k++) {
		for (b = flex->children, i = 0; b != NULL; b = b->next, i++) {
			struct lage l = lage(flex, b, n);
			uint32_t breit = (1u << l.breit) - 1;
			int y, j;
			if (lh__box_is_absolute(b)) {
				z[i] = (struct ns_zelle){ .zeile = k > 0 ? min(zeile, max(tiefste - 1, 0)) : 0, .hoch = 1 };
				continue;
			}
			if ((l.y > 0) != (k == 0))
				continue;
			y = l.y > 0 ? min(l.y, 100) - 1 : zeile;
			x = l.x > 0 ? l.x - 1 : l.y > 0 ? 0 : frei;
			if (l.y == 0 && l.x > 0 && x < frei)
				y = min(y + 1, zeilen - 1);
			while (l.y > 0 ? l.x == 0 && x + l.breit < n && (belegt[y] & breit << x) :
					 y + 1 < zeilen && (x + l.breit > n || (belegt[y] & breit << x))) {
				if (l.x > 0 || (l.y == 0 && x + l.breit >= n)) {
					y++;
					x = l.x > 0 ? x : 0;
				} else {
					x++;
				}
			}
			x = min(x, n - l.breit);
			l.hoch = min(l.hoch, zeilen - y);
			for (j = 0; j < l.hoch; j++)
				belegt[y + j] |= breit << x;
			if (l.y == 0) {
				zeile = y;
				frei = x + l.breit;
			}
			z[i] = (struct ns_zelle){ .zeile = y, .hoch = l.hoch, .x = x, .breite = l.breit };
			tiefste = max(tiefste, y + l.hoch);
			if (l.breit == 1) {
				if (s[x].art == INHALT && s[x].wert < b->max_width)
					s[x].wert = b->max_width;
				if (s[x].min < ns_inhalt_min(b))
					s[x].min = ns_inhalt_min(b);
			}
		}
	}
	x = 0;
	free(belegt);

	/* Breiten: feste zuerst, dann nach Inhalt, den Rest nach Anteilen */
	rest = breite - abstand * (n - 1);
	hoechstens(s, n, rest);
	for (k = 0; k < n; k++) {
		if (s[k].art == FEST) {
			rest -= s[k].wert;
		} else if (s[k].art == ANTEIL) {
			anteile += s[k].wert;
		} else {
			inhalt += s[k].wert;
			inhalt_n++;
		}
	}
	if (rest < 0)
		rest = 0;
	for (k = 0; k < n; k++) {
		if (s[k].art == INHALT && inhalt > rest)
			s[k].breite = (int)((int64_t)s[k].wert * rest / inhalt);
		else if (s[k].art == INHALT)
			s[k].breite = s[k].wert + (anteile == 0 ? (rest - inhalt) / inhalt_n : 0);
		else if (s[k].art == FEST)
			s[k].breite = s[k].wert;
	}
	rest = rest > inhalt ? rest - inhalt : 0;
	for (k = 0; k < n; k++) {
		if (s[k].art == ANTEIL && anteile > 0) {
			int vorher = (int)((int64_t)rest * summe / anteile);
			summe += s[k].wert;
			s[k].breite = (int)((int64_t)rest * summe / anteile) - vorher;
		}
		/* neben festen Spalten nie schmaler als ein Wort */
		if (s[k].art != FEST && s[k].breite < s[k].min)
			s[k].breite = s[k].min < breite / n ? s[k].min : max(s[k].breite, breite / n);
		s[k].x = x;
		x += s[k].breite + abstand;
	}
	for (b = flex->children, i = 0; b != NULL; b = b->next, i++) {
		int a = z[i].x, e = a + z[i].breite - 1;
		if (lh__box_is_absolute(b))
			continue;
		z[i].x = s[a].x;
		z[i].breite = s[e].x + s[e].breite - s[a].x;
	}
	return max(tiefste, 1);
}
