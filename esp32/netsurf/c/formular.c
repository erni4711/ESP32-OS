/* ESP32-OS, B7: Formular-Ereignisse für Skripte.
 *
 * NetSurf 3.11 schickt Formulare ab und ändert Textfelder, ohne Skripten
 * Bescheid zu geben, und folgt Links auch dann, wenn ein Skript den Klick
 * abbricht. Die Kopien von box_textarea.c und interaction.c (build.rs)
 * rufen hier:
 * - ns_feld_eingabe_melden: nach einem Tastendruck, der den Text eines
 *   Feldes geändert hat, „input“ ans Feld (sprudelt, nicht abbrechbar);
 * - ns_formular_absenden_erlaubt: vor dem Abschicken (Eingabetaste,
 *   Absendeknopf) „submit“ ans Formular – ruft ein Skript
 *   preventDefault(), wird nicht abgeschickt. Fehlt ein Pflichtfeld
 *   (`required`), kommt stattdessen ein Hinweis und das Feld ins Bild;
 * - ns_formular_zuruecksetzen: Knopf „Zurücksetzen“: nach „reset“
 *   (abbrechbar) alle Felder auf ihre Vorgabe;
 * - ns_bedienung_gewechselt: Kästchen, Optionsfeld oder Auswahlliste per
 *   Tippen geändert – „input“ und „change“ (sprudeln, nicht abbrechbar);
 * - ns_feld_vorgabe_sichern: libdom nimmt beim ersten Setzen von value den
 *   Wert als Vorgabe (defaultValue), wenn das Feld kein value-Attribut
 *   hatte – vorher die leere Vorgabe festhalten (Tippen, Skript);
 * - ns_ereignis_frei: ein Ereignis zustellen; false nur, wenn es zugestellt
 *   und abgebrochen wurde (Fehler zählen als frei, wie ohne Skript).
 */
#include <stdbool.h>
#include <string.h>

#include <dom/dom.h>

#include "utils/corestrings.h"
#include "netsurf/browser_window.h"
#include "netsurf/content.h"
#include "netsurf/plotters.h"
#include "content/content.h"
#include "content/content_protected.h"
#include "css/utils.h"
#include "desktop/browser_private.h"
#include "desktop/textarea.h"
#include "html/box.h"
#include "html/box_inspect.h"
#include "html/font.h"
#include "html/form_internal.h"
#include "html/private.h"

#include "meldung.h"

bool ns_ereignis_frei(dom_string *typ, dom_node *ziel, bool sprudelt, bool abbrechbar);
bool ns_formular_absenden_erlaubt(struct form *form);
void ns_formular_zuruecksetzen(struct form *form);
void ns_auswahl_nachziehen(struct form_control *g, bool zurueck); /* js_quickjs.c */
void ns_feld_eingabe_melden(struct form_control *g, const char *vorher);
void ns_feld_vorgabe_sichern(dom_node *n);
void ns_bedienung_gewechselt(dom_node *n);

bool ns_ereignis_frei(dom_string *typ, dom_node *ziel, bool sprudelt, bool abbrechbar)
{
	dom_event *e = NULL;
	bool erfolg = true;
	if (ziel == NULL || dom_event_create(&e) != DOM_NO_ERR)
		return true;
	if (dom_event_init(e, typ, sprudelt, abbrechbar) == DOM_NO_ERR) {
		dom_node_ref(ziel);
		if (dom_event_target_dispatch_event(ziel, e, &erfolg) != DOM_NO_ERR)
			erfolg = true;
		dom_node_unref(ziel);
	}
	dom_event_unref(e);
	return erfolg;
}

static bool hat_attribut(void *n, const char *name)
{
	dom_string *s = NULL;
	bool da = false;
	if (n == NULL || dom_string_create_interned((const uint8_t *)name, strlen(name), &s) != DOM_NO_ERR)
		return false;
	if (dom_element_has_attribute((dom_element *)n, s, &da) != DOM_NO_ERR)
		da = false;
	dom_string_unref(s);
	return da;
}

/* Fehlt hier eine Angabe? */
static bool ist_leer(const struct form *form, const struct form_control *g)
{
	switch (g->type) {
	case GADGET_TEXTBOX:
	case GADGET_PASSWORD:
	case GADGET_TEXTAREA:
	case GADGET_FILE:
		return g->value == NULL || g->value[0] == '\0';
	case GADGET_CHECKBOX:
		return !g->selected;
	case GADGET_RADIO:
		for (const struct form_control *r = form->controls; r != NULL; r = r->next)
			if (r->type == GADGET_RADIO && r->selected && r->name != NULL && g->name != NULL &&
			    strcmp(r->name, g->name) == 0)
				return false;
		return !g->selected;
	case GADGET_SELECT:
		return !g->data.select.multiple && g->data.select.current != NULL &&
			g->data.select.current->value != NULL && g->data.select.current->value[0] == '\0';
	default:
		return false;
	}
}

/* Das erste sichtbare Pflichtfeld (`required`) ohne Angabe oder NULL */
static struct form_control *pflicht_fehlt(const struct form *form)
{
	if (hat_attribut(form->node, "novalidate"))
		return NULL;
	for (struct form_control *g = form->controls; g != NULL; g = g->next)
		if (g->type == GADGET_SUBMIT && hat_attribut(g->node, "formnovalidate"))
			return NULL;
	for (struct form_control *g = form->controls; g != NULL; g = g->next)
		if (g->box != NULL && !g->disabled && g->html != NULL && hat_attribut(g->node, "required") && ist_leer(form, g))
			return g;
	return NULL;
}

void ns_formular_zuruecksetzen(struct form *form)
{
	if (form == NULL || !ns_ereignis_frei(corestring_dom_reset, form->node, true, true))
		return;
	for (struct form_control *g = form->controls; g != NULL; g = g->next) {
		dom_html_input_element *n = g->node;
		dom_string *s = NULL;
		bool an = false;
		if (n == NULL)
			continue;
		switch (g->type) {
		case GADGET_TEXTAREA:
			if (dom_node_get_text_content((dom_node *)n, &s) != DOM_NO_ERR)
				s = NULL;
			if (s != NULL || dom_string_create((const uint8_t *)"", 0, &s) == DOM_NO_ERR)
				dom_html_text_area_element_set_value((dom_html_text_area_element *)n, s);
			break;
		case GADGET_TEXTBOX:
		case GADGET_PASSWORD:
			ns_feld_vorgabe_sichern((dom_node *)n);
			if (dom_html_input_element_get_default_value(n, &s) != DOM_NO_ERR)
				s = NULL;
			if (s != NULL || dom_string_create((const uint8_t *)"", 0, &s) == DOM_NO_ERR)
				dom_html_input_element_set_value(n, s);
			break;
		case GADGET_CHECKBOX:
		case GADGET_RADIO:
			if (dom_html_input_element_get_default_checked(n, &an) != DOM_NO_ERR)
				an = false;
			dom_html_input_element_set_checked(n, an);
			g->selected = an;
			break;
		case GADGET_SELECT:
			ns_auswahl_nachziehen(g, true);
			continue;
		default:
			continue;
		}
		if (s != NULL)
			dom_string_unref(s);
		if (g->box == NULL)
			continue;
		if (g->type != GADGET_CHECKBOX && g->type != GADGET_RADIO && g->data.text.ta != NULL)
			form_gadget_sync_with_dom(g);
		if (g->html != NULL)
			html__redraw_a_box(g->html, g->box);
	}
}

bool ns_formular_absenden_erlaubt(struct form *form)
{
	struct form_control *g = form != NULL ? pflicht_fehlt(form) : NULL;
	if (g != NULL) {
		union content_msg_data m = {0};
		m.scroll.area = true;
		box_coords(g->box, &m.scroll.x0, &m.scroll.y0);
		m.scroll.x1 = m.scroll.x0 + g->box->width;
		m.scroll.y1 = m.scroll.y0 + g->box->height;
		content_broadcast(&g->html->base, CONTENT_MSG_SCROLL, &m);
		if (g->html->bw != NULL)
			ns_meldung_pflichtfeld(browser_window_get_root(g->html->bw)->window);
		return false;
	}
	return form == NULL || ns_ereignis_frei(corestring_dom_submit, form->node, true, true);
}

void ns_feld_eingabe_melden(struct form_control *g, const char *vorher)
{
	const char *jetzt = g->value != NULL ? g->value : "";
	if (g->node == NULL || strcmp(jetzt, vorher != NULL ? vorher : "") == 0)
		return;
	ns_ereignis_frei(corestring_dom_input, g->node, true, false);
}

void ns_feld_vorgabe_sichern(dom_node *n)
{
	dom_string *s = NULL;
	if (n == NULL)
		return;
	if (dom_html_input_element_get_default_value((dom_html_input_element *)n, &s) == DOM_NO_ERR && s != NULL) {
		dom_string_unref(s);
		return;
	}
	dom_html_input_element_set_default_value((dom_html_input_element *)n, NULL);
}

void ns_bedienung_gewechselt(dom_node *n)
{
	ns_ereignis_frei(corestring_dom_input, n, true, false);
	ns_ereignis_frei(corestring_dom_change, n, true, false);
}

/* redraw.c-Kopie: Zu einem durchsichtigen Kästchen zeichnet die Seite ihr
 * eigenes, den Haken darin aber meist als Vektorbild, das hier fehlt. Darum
 * nur den Haken oder Punkt zeichnen; grosse sind unsichtbare Schaltflächen. */
/* Pfeil einer Auswahl; `x` rechter Rand, `y` Mitte. Ohne ihn sieht sie aus wie
 * ein Textfeld. */
void ns_auswahl_pfeil(const struct redraw_context *ctx, const struct box *box, int x, int y);
void ns_auswahl_pfeil(const struct redraw_context *ctx, const struct box *box, int x, int y)
{
	const int p[] = {x - 16, y - 3, x - 6, y - 3, x - 11, y + 3};
	plot_style_t s = {.fill_type = PLOT_OP_TYPE_SOLID};
	css_color f;
	int32_t eigen;
	if (css_computed_widows(box->style, &eigen) == CSS_WIDOWS_SET && eigen == 1)
		return;
	css_computed_color(box->style, &f);
	s.fill_colour = nscss_color_to_ns(f);
	ctx->plot->polygon(ctx, &s, p, 3);
}

void ns_haken(const struct redraw_context *ctx, const struct box *box, int x, int y, int b, int h);
void ns_haken(const struct redraw_context *ctx, const struct box *box, int x, int y, int b, int h)
{
	static const uint8_t ecken[] = {18, 52, 28, 42, 42, 58, 74, 22, 84, 32, 42, 78};
	plot_style_t s = {.fill_type = PLOT_OP_TYPE_SOLID};
	css_color f;
	int p[12];
	if (!box->gadget->selected || box->width > 28 || box->height > 28)
		return;
	css_computed_color(box->style, &f);
	s.fill_colour = nscss_color_to_ns(f);
	for (int i = 0; i < 12; i += 2) {
		p[i] = x + b * ecken[i] / 100;
		p[i + 1] = y + h * ecken[i + 1] / 100;
	}
	if (box->gadget->type == GADGET_CHECKBOX)
		ctx->plot->polygon(ctx, &s, p, 6);
	else if (box->gadget->type == GADGET_RADIO)
		ctx->plot->disc(ctx, &s, x + b / 2, y + h / 2, b * 3 / 10);
}

/* redraw.c-Kopie: der `placeholder` eines leeren Felds, matter als sein Text,
 * in der ersten Zeile (Grundlinie wie in desktop/textarea.c) */
void ns_platzhalter(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale, int x, int y,
		    const struct rect *clip, colour hinter);
void ns_platzhalter(const struct redraw_context *ctx, const struct box *box, const css_unit_ctx *u, float scale, int x, int y,
		    const struct rect *clip, colour hinter)
{
	const struct form_control *g = box->gadget;
	int links = box->padding[LEFT], hoehe = box->padding[TOP] + box->height + box->padding[BOTTOM], zeile, unten;
	dom_string *name = NULL, *text = NULL;
	plot_font_style_t stil;
	struct rect r = *clip;
	/* (`::placeholder { color: transparent }`: c/css_vorbereitung.c) */
	if (g->node == NULL || g->data.text.ta == NULL || textarea_get_text(g->data.text.ta, NULL, 0) > 1 ||
	    css_computed_column_span(box->style) == CSS_COLUMN_SPAN_ALL)
		return;
	if (dom_string_create((const uint8_t *)"placeholder", 11, &name) != DOM_NO_ERR)
		return;
	if (dom_element_get_attribute(g->node, name, &text) != DOM_NO_ERR)
		text = NULL;
	dom_string_unref(name);
	if (text == NULL)
		return;
	font_plot_style_from_css(u, box->style, &stil);
	zeile = (int)(FIXTOFLT(nscss_screen_dpi) / 72 * 1.3f * stil.size / PLOT_STYLE_SCALE);
	unten = g->type == GADGET_TEXTAREA ? (zeile * 3 + 2) / 4 + box->padding[TOP] : (2 * hoehe + zeile + 2) / 4;
	stil.size = (plot_style_fixed)(stil.size * scale);
	stil.background = hinter;
	/* fünf Teile Schrift, drei Teile Grund */
	stil.foreground = ((((stil.foreground & 0xff00ff) * 5 + (hinter & 0xff00ff) * 3) >> 3) & 0xff00ff) |
			  ((((stil.foreground & 0xff00) * 5 + (hinter & 0xff00) * 3) >> 3) & 0xff00);
	x += (int)(links * scale);
	if (r.x0 < x)
		r.x0 = x;
	if (r.x1 > x + (int)(box->width * scale))
		r.x1 = x + (int)(box->width * scale);
	if (r.x0 < r.x1) {
		ctx->plot->clip(ctx, &r);
		ctx->plot->text(ctx, &stil, x, y + (int)(unten * scale), dom_string_data(text), dom_string_byte_length(text));
	}
	dom_string_unref(text);
}
