/* ESP32-OS, Browser: Text aus `::before` und `::after`, Leerzeichen zwischen
 * den Teilen einer Zeile.
 *
 * NetSurf 3.11 legt für `::before`/`::after` nur leere Blöcke an (für
 * „clearfix“): Trennpunkte, Pfeile, Aufzählungszeichen und Beschriftungen aus
 * `content` fehlten. Aufgerufen aus der Kopie von box_construct.c
 * (esp32/netsurf/build.rs). Zähler (`counter()`) und Bilder gibt es nicht.
 */
#include <ctype.h>
#include <stdbool.h>
#include <string.h>
#include <strings.h>

#include <dom/dom.h>
#include <libcss/libcss.h>

#include "utils/corestrings.h"
#include "utils/nsurl.h"
#include "utils/talloc.h"
#include "netsurf/content.h"
#include "css/utils.h"
#include "html/private.h"
#include "html/box.h"
#include "html/box_construct.h"
#include "html/box_manipulate.h"
#include "html/form_internal.h"
#include "html/object.h"
#include "utils/nsoption.h"

#include "ns_erzeugt.h"
#include "ns_raster.h"

/* Beginn eines Teils ohne eigenen Inhalt (`<b>`, `<a>`)? */
static bool beginn(const struct box *b)
{
	return b->type == BOX_INLINE && b->object == NULL && b->gadget == NULL && !(b->flags & (IS_REPLACED | REPLACE_DIM | IFRAME));
}

/* Nach `b` steht ein Leerzeichen. NetSurf merkte es sich am Kasten davor; am
 * Beginn eines Teils („<a>Titel</a><span> (x)“) ging es verloren. Es gehört
 * zum letzten Inhalt der Zeile, und zwei fallen zusammen. */
void ns_luecke(struct box *b)
{
	struct box *hier = NULL;
	for (; b != NULL && b->type != BOX_BR; b = b->prev) {
		if (beginn(b) || b->type == BOX_FLOAT_LEFT || b->type == BOX_FLOAT_RIGHT ||
		    (b->type == BOX_INLINE_BLOCK && (css_computed_position(b->style) == CSS_POSITION_ABSOLUTE ||
						     css_computed_position(b->style) == CSS_POSITION_FIXED)))
			continue;
		if (hier == NULL)
			hier = b;
		if (b->space != 0)
			return;
		if (b->type != BOX_INLINE_END) {
			hier->space = UNKNOWN_WIDTH;
			return;
		}
	}
}

/* Schrift aus Symbolen, deren Namen im Text stehen („arrow_left“)? */
bool ns_symbolschrift(const css_computed_style *s)
{
	lwc_string **namen = NULL;
	css_computed_font_family(s, &namen);
	return namen != NULL && namen[0] != NULL &&
	       (strcasestr(lwc_string_data(namen[0]), "material symbols") != NULL || strcasestr(lwc_string_data(namen[0]), "icons") != NULL);
}

/* Was `content` ergibt; NULL: nichts, das sich zeigen lässt */
static char *inhalt(dom_node *n, void *ctx, const css_computed_content_item *c)
{
	char *t = talloc_strdup(ctx, "");
	for (; t != NULL && c->type != CSS_COMPUTED_CONTENT_NONE; c++) {
		dom_string *name = NULL, *wert = NULL;
		const char *s = "";
		switch (c->type) {
		case CSS_COMPUTED_CONTENT_STRING:
			s = lwc_string_data(c->data.string);
			break;
		case CSS_COMPUTED_CONTENT_ATTR:
			if (dom_string_create_interned((const uint8_t *)lwc_string_data(c->data.attr), lwc_string_length(c->data.attr), &name) == DOM_NO_ERR) {
				dom_element_get_attribute(n, name, &wert);
				dom_string_unref(name);
			}
			if (wert != NULL)
				s = dom_string_data(wert);
			break;
		case CSS_COMPUTED_CONTENT_OPEN_QUOTE:
			s = "\342\200\234";
			break;
		case CSS_COMPUTED_CONTENT_CLOSE_QUOTE:
			s = "\342\200\235";
			break;
		default:
			talloc_free(t);
			return NULL;
		}
		t = talloc_asprintf_append(t, "%s", s);
		if (wert != NULL)
			dom_string_unref(wert);
	}
	return t;
}

/* Art des Elements (`<details>` …) */
static dom_html_element_type art_von(dom_node *n)
{
	dom_node_type t;
	dom_html_element_type a;
	return n != NULL && dom_node_get_node_type(n, &t) == DOM_NO_ERR && t == DOM_ELEMENT_NODE &&
			       dom_html_element_get_tag_type((dom_html_element *)n, &a) == DOM_NO_ERR
		       ? a
		       : DOM_HTML_ELEMENT_TYPE__UNKNOWN;
}

/* `<details>`, in dem `n` direkt steht (mit Referenz), sonst NULL; `offen`:
 * Es ist aufgeklappt */
static dom_node *klappe(dom_node *n, bool *offen, dom_string **name)
{
	dom_node *d = NULL;
	*offen = false;
	if (dom_node_get_parent_node(n, &d) != DOM_NO_ERR || d == NULL)
		return NULL;
	if (art_von(d) != DOM_HTML_ELEMENT_TYPE_DETAILS || dom_string_create_interned((const uint8_t *)"open", 4, name) != DOM_NO_ERR) {
		dom_node_unref(d);
		return NULL;
	}
	dom_element_has_attribute(d, *name, offen);
	return d;
}

/* Steht `n` in einem zugeklappten `<details>`? */
bool ns_zugeklappt(dom_node *n)
{
	bool offen;
	dom_string *name;
	dom_node *d = klappe(n, &offen, &name);
	if (d == NULL)
		return false;
	dom_string_unref(name);
	dom_node_unref(d);
	return !offen && art_von(n) != DOM_HTML_ELEMENT_TYPE_SUMMARY;
}

/* Lässt sich bedienen oder bringt eigenen Inhalt mit */
static bool zum_bedienen(dom_html_element_type a)
{
	switch (a) {
	case DOM_HTML_ELEMENT_TYPE_A: case DOM_HTML_ELEMENT_TYPE_BUTTON: case DOM_HTML_ELEMENT_TYPE_INPUT:
	case DOM_HTML_ELEMENT_TYPE_SELECT: case DOM_HTML_ELEMENT_TYPE_TEXTAREA: case DOM_HTML_ELEMENT_TYPE_FORM:
	case DOM_HTML_ELEMENT_TYPE_LABEL: case DOM_HTML_ELEMENT_TYPE_SUMMARY: case DOM_HTML_ELEMENT_TYPE_DIALOG:
	case DOM_HTML_ELEMENT_TYPE_IFRAME: case DOM_HTML_ELEMENT_TYPE_OBJECT: case DOM_HTML_ELEMENT_TYPE_EMBED:
	case DOM_HTML_ELEMENT_TYPE_VIDEO: case DOM_HTML_ELEMENT_TYPE_AUDIO:
		return true;
	default:
		return false;
	}
}

/* Zeichen Text unter `n`, gezählt bis `genug`; `schmuck`: Bedienbares gilt gleich als genug */
static int text_in(dom_node *n, int genug, bool schmuck, int tiefe)
{
	dom_node *k = NULL, *w;
	int z = 0;
	if (tiefe > 60)
		return schmuck ? genug : 0;
	if (dom_node_get_first_child(n, &k) != DOM_NO_ERR)
		return 0;
	while (k != NULL) {
		dom_node_type t;
		dom_string *s = NULL;
		if (z < genug && dom_node_get_node_type(k, &t) == DOM_NO_ERR) {
			const dom_html_element_type a = art_von(k);
			if (t == DOM_TEXT_NODE && dom_characterdata_get_data(k, &s) == DOM_NO_ERR && s != NULL) {
				const char *d = dom_string_data(s);
				for (size_t i = dom_string_byte_length(s); i > 0 && z < genug; i--)
					z += !isspace((unsigned char)d[i - 1]) && (d[i - 1] & 0xC0) != 0x80;
				dom_string_unref(s);
			} else if (t == DOM_ELEMENT_NODE && a != DOM_HTML_ELEMENT_TYPE_SCRIPT && a != DOM_HTML_ELEMENT_TYPE_STYLE &&
				   a != DOM_HTML_ELEMENT_TYPE_NOSCRIPT && a != DOM_HTML_ELEMENT_TYPE_TEMPLATE) {
				z = schmuck && zum_bedienen(a) ? genug : z + text_in(k, genug - z, schmuck, tiefe + 1);
			}
		}
		w = NULL;
		dom_node_get_next_sibling(k, &w);
		dom_node_unref(k);
		k = w;
	}
	return z;
}

/* Ladebild: liegt über dem ganzen Schirm, fast ohne Text, nichts zu bedienen,
 * und darunter steht eine Seite. Wegnehmen würde es ein Skript; ohne JavaScript
 * bliebe es für immer (zvb.ch). */
bool ns_ladebild(html_content *c, dom_node *n, const css_computed_style *s, const css_computed_style *eltern, const struct box *um)
{
	const uint8_t lage = css_computed_position(s);
	css_fixed z = 0, v = 0, l[4] = { 0 }, b = 0, h = 0;
	css_unit e, eb = CSS_UNIT_PX, eh = CSS_UNIT_PX;
	uint8_t a[4];
	bool ja = false;
	if (c->enable_scripting || eltern == NULL || (lage != CSS_POSITION_FIXED && lage != CSS_POSITION_ABSOLUTE))
		return false;
	/* eigene Ebene, z-index ab 1 (ns_ebene() in c/raster.c: Wert + 2, vererbt sich) */
	css_computed_stroke_opacity(s, &z);
	css_computed_stroke_opacity(eltern, &v);
	if (z == v || z < INTTOFIX(3))
		return false;
	a[0] = css_computed_left(s, &l[0], &e);
	a[1] = css_computed_right(s, &l[1], &e);
	a[2] = css_computed_top(s, &l[2], &e);
	a[3] = css_computed_bottom(s, &l[3], &e);
	if ((a[0] == CSS_LEFT_SET && l[0] != 0) || (a[2] == CSS_TOP_SET && l[2] != 0))
		return false;
	if (!(a[0] == CSS_LEFT_SET && a[1] == CSS_RIGHT_SET && l[1] == 0) &&
	    !(css_computed_width(s, &b, &eb) == CSS_WIDTH_SET && (eb == CSS_UNIT_PCT || eb == CSS_UNIT_VW) && b >= INTTOFIX(100) && b < NS_GEMISCHT))
		return false;
	if (!(a[2] == CSS_TOP_SET && a[3] == CSS_BOTTOM_SET && l[3] == 0) &&
	    !(css_computed_height(s, &h, &eh) == CSS_HEIGHT_SET && (eh == CSS_UNIT_PCT || eh == CSS_UNIT_VH) && h >= INTTOFIX(100) && h < NS_GEMISCHT))
		return false;
	/* `absolute` nur, wenn es an der Seite hängt und nicht an einer Karte */
	for (; lage == CSS_POSITION_ABSOLUTE && um != NULL && um->parent != NULL && um->parent->parent != NULL; um = um->parent)
		if (um->style != NULL && css_computed_position(um->style) != CSS_POSITION_STATIC)
			return false;
	if (zum_bedienen(art_von(n)) || text_in(n, 41, true, 0) > 40)
		return false;
	for (dom_node *k = dom_node_ref(n), *p; k != NULL; k = p) {
		p = NULL;
		if (art_von(k) == DOM_HTML_ELEMENT_TYPE_BODY)
			ja = text_in(k, 100, false, 0) >= 100;
		else
			dom_node_get_parent_node(k, &p);
		dom_node_unref(k);
	}
	return ja;
}

static bool gefragt; /* eine Regel hängt an `:checked` */

/* `:checked` (css_select.c-Kopie) */
bool ns_gewaehlt(dom_node *n)
{
	bool an = false;
	if (art_von(n) == DOM_HTML_ELEMENT_TYPE_INPUT) {
		gefragt = true;
		dom_html_input_element_get_checked((dom_html_input_element *)n, &an);
	}
	return an;
}

/* Kästchen oder Wahlknopf umgeschaltet: dem Skript melden, Regeln mit
 * `:checked` neu anwenden */
void ns_umgestellt(html_content *c, dom_node *n)
{
	ns_bedienung_gewechselt(n);
	if (gefragt)
		ns_js_getippt(c);
}

static void stellen(html_content *c, dom_node *n, bool an)
{
	struct box *b = box_for_node(n);
	dom_html_input_element_set_checked((dom_html_input_element *)n, an);
	if (b != NULL && b->gadget != NULL) {
		b->gadget->selected = an;
		html__redraw_a_box(c, b);
	}
}

/* Alle `<input>` unter `n` */
static dom_nodelist *eingaben(dom_node *n, bool seite)
{
	dom_nodelist *l = NULL;
	if (seite)
		dom_document_get_elements_by_tag_name((dom_document *)n, corestring_dom_INPUT, &l);
	else
		dom_element_get_elements_by_tag_name((dom_element *)n, corestring_dom_INPUT, &l);
	return l;
}

/* `n` ist ein Wahlknopf (`radio`) oder ein Kästchen */
static bool von_art(dom_node *n, lwc_string *art)
{
	dom_string *t = NULL;
	bool ja;
	dom_html_input_element_get_type((dom_html_input_element *)n, &t);
	ja = t != NULL && dom_string_caseless_lwc_isequal(t, art);
	if (t != NULL)
		dom_string_unref(t);
	return ja;
}

/* Getippt auf eine Beschriftung: schaltet ihr Kästchen oder ihren Wahlknopf */
static void beschriftung(html_content *c, dom_node *l)
{
	dom_string *s = NULL, *t;
	dom_node *n = NULL, *a;
	dom_nodelist *alle = NULL;
	bool an = false, aus = false, knopf;
	dom_html_label_element_get_html_for((dom_html_label_element *)l, &s);
	if (s != NULL && dom_string_byte_length(s) > 0)
		dom_document_get_element_by_id(c->document, s, (dom_element **)&n);
	else if ((alle = eingaben(l, false)) != NULL) {
		dom_nodelist_item(alle, 0, &n);
		dom_nodelist_unref(alle);
	}
	if (s != NULL)
		dom_string_unref(s);
	if (n == NULL)
		return;
	if (art_von(n) == DOM_HTML_ELEMENT_TYPE_INPUT) {
		knopf = von_art(n, corestring_lwc_radio);
		dom_html_input_element_get_checked((dom_html_input_element *)n, &an);
		dom_html_input_element_get_disabled((dom_html_input_element *)n, &aus);
		if (!aus && (knopf ? !an : von_art(n, corestring_lwc_checkbox))) {
			s = NULL;
			if (knopf)
				dom_html_input_element_get_name((dom_html_input_element *)n, &s);
			/* die anderen der Gruppe */
			alle = s != NULL ? eingaben((dom_node *)c->document, true) : NULL;
			for (uint32_t i = 0; alle != NULL && dom_nodelist_item(alle, i, &a) == DOM_NO_ERR && a != NULL; i++) {
				t = NULL;
				dom_html_input_element_get_name((dom_html_input_element *)a, &t);
				if (t != NULL && dom_string_isequal(s, t) && von_art(a, corestring_lwc_radio))
					stellen(c, a, false);
				if (t != NULL)
					dom_string_unref(t);
				dom_node_unref(a);
			}
			if (alle != NULL)
				dom_nodelist_unref(alle);
			if (s != NULL)
				dom_string_unref(s);
			stellen(c, n, !an);
			ns_ereignis_frei(corestring_dom_click, n, true, true);
			ns_umgestellt(c, n);
		}
	}
	dom_node_unref(n);
}

/* Getippt auf `n`: In einem `<summary>` klappt es sein `<details>` auf oder
 * zu, in einem `<label>` schaltet es (interaction.c-Kopie) */
void ns_klappen(html_content *c, dom_node *n)
{
	dom_node *p, *d;
	dom_string *name;
	bool offen;
	for (n = dom_node_ref(n); n != NULL; n = p) {
		if (art_von(n) == DOM_HTML_ELEMENT_TYPE_LABEL) {
			beschriftung(c, n);
			dom_node_unref(n);
			return;
		}
		if (art_von(n) == DOM_HTML_ELEMENT_TYPE_SUMMARY && (d = klappe(n, &offen, &name)) != NULL) {
			if (offen)
				dom_element_remove_attribute(d, name);
			else
				dom_element_set_attribute(d, name, name);
			dom_string_unref(name);
			dom_node_unref(d);
			dom_node_unref(n);
			ns_js_getippt(c);
			return;
		}
		p = NULL;
		dom_node_get_parent_node(n, &p);
		dom_node_unref(n);
	}
}

/* Neuer Kasten der Art `art` als letztes Kind von `in`, Verweis wie `von` */
static struct box *kasten(html_content *c, struct box *in, const struct box *von, const css_computed_style *stil, box_type art)
{
	struct box *b = box_create(NULL, (css_computed_style *)stil, false, von->href, von->target, von->title, NULL, c->bctx);
	if (b != NULL) {
		b->type = art;
		box_add_child(in, b);
	}
	return b;
}

/* Zeile am Ende von `b`: die letzte oder eine neue */
static struct box *zeile(html_content *c, struct box *b)
{
	struct box *z = b->last;
	if (z == NULL || z->type != BOX_INLINE_CONTAINER) {
		z = box_create(NULL, NULL, false, NULL, NULL, NULL, NULL, c->bctx);
		if (z != NULL) {
			z->type = BOX_INLINE_CONTAINER;
			box_add_child(b, z);
		}
	}
	return z;
}

/* Pfeil vor einem `<summary>`, wenn die Seite ihn nicht abschaltet */
void ns_klappzeichen(dom_node *n, html_content *c, struct box *box)
{
	dom_string *name;
	dom_node *d;
	struct box *t;
	bool offen;
	if (box->type != BOX_BLOCK || art_von(n) != DOM_HTML_ELEMENT_TYPE_SUMMARY ||
	    css_computed_list_style_type(box->style) == CSS_LIST_STYLE_TYPE_NONE || (d = klappe(n, &offen, &name)) == NULL)
		return;
	dom_string_unref(name);
	dom_node_unref(d);
	t = zeile(c, box);
	t = t != NULL ? kasten(c, t, box, box->style, BOX_TEXT) : NULL;
	if (t != NULL) {
		t->text = talloc_strdup(c->bctx, offen ? "\342\226\276" : "\342\226\270");
		t->length = t->text != NULL ? 3 : 0;
		t->space = UNKNOWN_WIDTH;
	}
}

/* Hintergrundbild oder Maske; NULL: keines */
static lwc_string *hintergrundbild(const css_computed_style *s)
{
	lwc_string *u = NULL;
	return css_computed_background_image(s, &u) == CSS_BACKGROUND_IMAGE_IMAGE && nsoption_bool(background_images) ? u : NULL;
}

/* Leer, aber zu sehen: Symbol, Strich, Punkt, Balken in einer deckenden
 * Farbe, frei gesetzt (`fest`) auch ein Schleier */
static bool zierde(const css_computed_style *s, bool danach, bool fest)
{
	css_color farbe = 0;
	css_fixed deckung;
	int32_t tiefe;
	const bool blass = css_computed_opacity(s, &deckung) == CSS_OPACITY_SET && deckung < INTTOFIX(1);
	css_computed_background_color(s, &farbe);
	/* `opacity` einer Farbe zeichnet c/svg.c nur bei `absolute` und `fixed` */
	return (hintergrundbild(s) != NULL ? !blass : fest ? farbe >> 24 != 0 : farbe >> 24 == 255 && !blass) &&
	       !(danach && css_computed_z_index(s, &tiefe) == CSS_Z_INDEX_SET && tiefe < 0);
}

/* `::before` bzw. `::after` (`danach`) von `box` mit dem Stil `stil`; `ic`:
 * die Zeile, wenn `box` selbst in einer steht */
void ns_erzeugt(dom_node *n, html_content *c, struct box *box, struct box *ic, const css_computed_style *stil, bool danach)
{
	const css_computed_content_item *teile;
	const bool innen = box->type == BOX_INLINE, flex = box->type == BOX_FLEX || box->type == BOX_INLINE_FLEX;
	bool block, fest, schwebt;
	struct box *gen = NULL, *t;
	css_fixed deckung;
	char *text;
	size_t l;
	uint8_t d;

	if (stil == NULL || css_computed_content(stil, &teile) != CSS_CONTENT_SET ||
	    !(innen || flex || box->type == BOX_BLOCK || box->type == BOX_INLINE_BLOCK || box->type == BOX_TABLE_CELL))
		return;
	d = ns_computed_display_static(stil);
	if (d == CSS_DISPLAY_NONE)
		return;
	block = !(d == CSS_DISPLAY_INLINE || d == CSS_DISPLAY_INLINE_BLOCK || d == CSS_DISPLAY_INLINE_FLEX || d == CSS_DISPLAY_INLINE_TABLE);
	fest = css_computed_position(stil) == CSS_POSITION_ABSOLUTE || css_computed_position(stil) == CSS_POSITION_FIXED;
	schwebt = !fest && !flex && (css_computed_float(stil) == CSS_FLOAT_LEFT || css_computed_float(stil) == CSS_FLOAT_RIGHT);
	/* ganz durchsichtig und ohne eigenen Platz: Schleier vor der Seite,
	 * solange kein Menü offen ist, Sprechblase vor dem Antippen */
	if (fest && css_computed_opacity(stil, &deckung) == CSS_OPACITY_SET && deckung == 0)
		return;
	text = inhalt(n, c->bctx, teile);
	if (text == NULL)
		return;
	/* Leeres: Blöcke wie bisher („clearfix“), sonst nur Sichtbares */
	if (text[0] == '\0' && !(block && box->type == BOX_BLOCK) && !((fest || flex || d == CSS_DISPLAY_INLINE_BLOCK) && zierde(stil, danach, fest)))
		return;

	if (flex || (block && !innen && !schwebt)) {
		gen = kasten(c, box, box, stil, BOX_BLOCK);
	} else {
		if (!innen)
			ic = zeile(c, box);
		if (ic == NULL)
			return;
		if (schwebt) {
			gen = kasten(c, ic, box, NULL, css_computed_float(stil) == CSS_FLOAT_LEFT ? BOX_FLOAT_LEFT : BOX_FLOAT_RIGHT);
			if (gen != NULL)
				gen = kasten(c, gen, box, stil, BOX_BLOCK);
		} else if (fest || d != CSS_DISPLAY_INLINE) {
			gen = kasten(c, ic, box, stil, BOX_INLINE_BLOCK);
		} else {
			gen = kasten(c, ic, box, stil, BOX_INLINE);
		}
	}
	if (gen != NULL && hintergrundbild(stil) != NULL) {
		nsurl *url;
		if (nsurl_create(lwc_string_data(hintergrundbild(stil)), &url) == NSERROR_OK) {
			html_fetch_object(c, url, gen, CONTENT_IMAGE, true);
			nsurl_unref(url);
		}
	}
	if (gen == NULL || text[0] == '\0' || ns_symbolschrift(stil))
		return;
	if (gen->type != BOX_INLINE) {
		ic = zeile(c, gen);
		if (ic == NULL)
			return;
	}

	/* Leerzeichen am Rand wie in box_construct_text() */
	if (text[0] == ' ') {
		ns_luecke(ic->last);
		text++;
	}
	l = strlen(text);
	t = kasten(c, ic, box, stil, BOX_TEXT);
	if (t == NULL)
		return;
	t->text = text;
	if (l > 0 && text[l - 1] == ' ') {
		t->space = UNKNOWN_WIDTH;
		l--;
	}
	t->length = l;
	if (gen->type == BOX_INLINE) {
		t = kasten(c, ic, box, stil, BOX_INLINE_END);
		if (t != NULL) {
			t->inline_end = gen;
			gen->inline_end = t;
		}
	}
}

/* Bild als eigener Kasten (`display: block`, Kind eines Flex-Kastens): Text
 * zeichnet NetSurf nur in Zeilen. Ist das Bild da, fällt die Zeile weg
 * (object.c-Kopie). */
void ns_ersatztext(html_content *c, struct box *box)
{
	struct box *z = box->text[0] != '\0' ? zeile(c, box) : NULL, *t = z != NULL ? kasten(c, z, box, box->style, BOX_TEXT) : NULL;
	if (t != NULL) {
		t->text = box->text;
		t->length = box->length;
	}
	box->text = NULL;
	box->length = 0;
}
