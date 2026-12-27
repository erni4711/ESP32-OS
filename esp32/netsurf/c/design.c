/* ESP32-OS, Browser: helles und dunkles Design.
 *
 * Wie in Safari: Ist das System dunkel, gelten die dunklen Regeln einer Seite,
 * die welche hat (`@media (prefers-color-scheme: dark)`); alle anderen bleiben
 * hell. Die Regeln selbst wählt libcss, das Design steht dafür in jedem
 * html_content (html.c-Kopie). Die eigenen Eigenschaften der Seite, `media` an
 * <link> und <style> und `matchMedia` fragen ebenfalls ns_dunkel()
 * (c/css_vorbereitung.c, js/vorspann.js). Nennt sie `color-scheme` mit `dark`,
 * sind auch die Farben dunkel, die sie dem Browser überlässt: Grund, Verweise
 * und Felder (ns_design_farben, res/default.css).
 *
 * Wechselt das System, lädt die gezeigte Seite neu und steht danach wieder an
 * derselben Stelle: Ihre Eigenschaften (`var()`) sind im Text der Stylesheets
 * schon eingesetzt. Das betrifft nur Seiten, die nach dem Design fragen, und
 * keine, die dabei etwas verlöre (ns_design_pruefen): Sie bleibt, wie sie
 * ist, bis zur nächsten. */
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include <dom/dom.h>
#include <libnsfb.h>
#include <libnsfb_event.h>

#include "utils/corestrings.h"
#include "utils/libdom.h"
#include "utils/nsurl.h"
#include "netsurf/browser_window.h"
#include "netsurf/content.h"
#include "netsurf/window.h"
#include "content/content.h"
#include "content/content_protected.h"
#include "content/hlcache.h"
#include "css/css.h"
#include "html/html.h"
#include "html/private.h"
#include "desktop/browser_private.h"
#include "desktop/gui_internal.h"
#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"

#include "aussehen.h"

void ns_design_seite(struct browser_window *bw);
void ns_design_pruefen(struct gui_window *gw);
void ns_design_geladen(struct gui_window *gw);
bool ns_wurzel_attribut(bool body, const char *name, size_t n, char *aus, size_t max);
void ns_design_farben(html_content *c);
int ns_css_schema(void); /* c/css_vorbereitung.c */
bool ns_schema_dunkel(const char *s, size_t n);
bool ns_feld_ausgefuellt(struct html_content *htmlc); /* c/neu_layout.c */
bool ns_netz_da(void);				       /* src/aussehen.rs */

/* Fenster, das zuletzt eine Seite holte: Ihr gehören die Stylesheets, die
 * gerade ankommen */
static struct browser_window *seite;
/* … und das neu lädt, weil das Design wechselte: wo die Seite stand */
static struct {
	struct gui_window *gw;
	int x, y;
} lage;

/* browser_window.c-Kopie: Das Hauptfenster `bw` holt eine neue Seite */
void ns_design_seite(struct browser_window *bw)
{
	seite = bw;
}

static html_content *html_von(struct hlcache_handle *h)
{
	return h != NULL && content_get_type(h) == CONTENT_HTML ? (html_content *)hlcache_handle_get_content(h) : NULL;
}

/* Die Seite, die gerade lädt (kein Rahmen darin) */
static html_content *ladende(void)
{
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g->bw == seite && seite != NULL)
			return html_von(seite->loading_content != NULL ? seite->loading_content : seite->current_content);
	return NULL;
}

/* Attribut `name` von <html> oder <body> der Seite, die gerade lädt; false:
 * Es fehlt (oder das Element ist noch nicht da) */
bool ns_wurzel_attribut(bool body, const char *name, size_t n, char *aus, size_t max)
{
	html_content *c = ladende();
	dom_element *wurzel = NULL;
	dom_node *el;
	dom_string *s = NULL, *wert = NULL;
	bool da = false;
	if (c == NULL || c->document == NULL || dom_document_get_document_element(c->document, &wurzel) != DOM_NO_ERR || wurzel == NULL)
		return false;
	el = (dom_node *)wurzel;
	if (body) {
		el = libdom_find_first_element((dom_node *)wurzel, corestring_lwc_body);
		dom_node_unref(wurzel);
	}
	if (el == NULL)
		return false;
	if (dom_string_create((const uint8_t *)name, n, &s) == DOM_NO_ERR) {
		if (dom_element_get_attribute(el, s, &wert) == DOM_NO_ERR && wert != NULL) {
			size_t l = dom_string_byte_length(wert);
			da = l < max;
			if (da) {
				memcpy(aus, dom_string_data(wert), l);
				aus[l] = '\0';
			}
			dom_string_unref(wert);
		}
		dom_string_unref(s);
	}
	dom_node_unref(el);
	return da;
}

/* Nächstes „color-scheme“ (auch in „prefers-color-scheme“) in s[0..n) */
static const char *schema_suchen(const char *s, size_t n)
{
	static const char wort[] = "color-scheme";
	for (const char *ende = s + n; s != NULL && (size_t)(ende - s) >= sizeof wort - 1; s++) {
		s = memchr(s, 'c', (size_t)(ende - s));
		if (s == NULL || (size_t)(ende - s) < sizeof wort - 1)
			return NULL;
		if (memcmp(s, wort, sizeof wort - 1) == 0)
			return s;
	}
	return NULL;
}

static bool fragt(struct hlcache_handle *h)
{
	size_t n = 0;
	const char *s = h != NULL ? (const char *)content_get_source_data(h, &n) : NULL;
	/* (der Text ist schon hergegeben: c/spaet.c, quellen_weg) */
	return (h != NULL && s == NULL) || schema_suchen(s, n) != NULL;
}

/* <meta name="color-scheme" content="light dark"> im Text der Seite? */
static bool schema_meta(const char *s, size_t n)
{
	const char *ende = s + n, *p = s;
	while ((p = schema_suchen(p, (size_t)(ende - p))) != NULL) {
		/* (so lang ist kein <meta>, und das Wort kann sehr oft vorkommen) */
		const char *a = p, *e = memchr(p, '>', ende - p < 400 ? (size_t)(ende - p) : 400);
		while (a > s && p - a < 400 && *a != '<' && *a != '>')
			a--;
		if (e != NULL && strncasecmp(a, "<meta", 5) == 0)
			return ns_schema_dunkel(a, (size_t)(e - a));
		p++;
	}
	return false;
}

/* css.c-Kopie: Gleich wählt libcss die Stile der Seite `c` aus. Soll sie
 * dunkle Farben des Browsers bekommen, steht das am Wurzelelement, und
 * res/default.css richtet sich danach. */
void ns_design_farben(html_content *c)
{
	char stil[256];
	size_t n = 0;
	const char *s = (const char *)content__get_source_data(&c->base, &n);
	dom_element *wurzel = NULL;
	dom_string *name = NULL;
	bool ja;
	/* (nach einem Umbau bleibt es, wie es ist) */
	if (c->select_ctx != NULL || c != ladende())
		return;
	if (ns_wurzel_attribut(false, "style", 5, stil, sizeof stil) && schema_suchen(stil, strlen(stil)) != NULL)
		ja = ns_schema_dunkel(stil, strlen(stil));
	else
		ja = ns_css_schema() >= 0 ? ns_css_schema() > 0 : s != NULL && schema_meta(s, n);
	if (!ja || dom_document_get_document_element(c->document, &wurzel) != DOM_NO_ERR || wurzel == NULL)
		return;
	if (dom_string_create((const uint8_t *)"ns-dunkel", 9, &name) == DOM_NO_ERR) {
		dom_element_set_attribute(wurzel, name, name);
		dom_string_unref(name);
	}
	dom_node_unref(wurzel);
}

/* Sieht die Seite in `bw` im anderen Design anders aus? */
static bool hat_design(struct browser_window *bw)
{
	struct html_stylesheet *sheets;
	unsigned n = 0;
	if (fragt(bw->current_content))
		return true;
	sheets = html_get_stylesheets(bw->current_content, &n);
	for (unsigned i = STYLESHEET_START; i < n; i++)
		if (fragt(sheets[i].sheet))
			return true;
	return false;
}

/* Die Seite neu laden; danach steht sie wieder an derselben Stelle */
void ns_an_ort_neu(struct gui_window *gw)
{
	int x, y;
	if (guit->window->get_scroll(gw, &x, &y) && browser_window_reload(gw->bw, true) == NSERROR_OK) {
		lage.gw = gw;
		lage.x = x;
		lage.y = y;
	}
}

/* Ist die Seite in `gw` noch im anderen Design gezeichnet, neu laden */
void ns_design_pruefen(struct gui_window *gw)
{
	struct browser_window *bw = gw != NULL ? gw->bw : NULL;
	html_content *c = bw != NULL ? html_von(bw->current_content) : NULL;
	const char *soll = ns_dunkel() ? "dark" : "light";
	static bool laedt;
	int x, y, h;
	/* (lädt sie noch, ist nachher noch einmal Zeit: ns_design_geladen) */
	if (laedt || c == NULL || bw->loading_content != NULL || c->media.prefers_color_scheme == NULL)
		return;
	if (strcmp(lwc_string_data(c->media.prefers_color_scheme), soll) == 0 || !hat_design(bw))
		return;
	/* Hier schreibt jemand oder hat schon etwas ausgefüllt; die Seite ist die
	 * Antwort auf ein Formular; oder sie käme jetzt nicht wieder */
	if (fbtk_get_caret(gw->browser, &x, &y, &h) || ns_feld_ausgefuellt(c) || bw->current_parameters.post_urlenc != NULL ||
	    bw->current_parameters.post_multipart != NULL)
		return;
	if (!ns_netz_da() && strncmp(nsurl_access(content_get_url(&c->base)), "http", 4) == 0)
		return;
	/* (Neu laden hält zuerst an, was lädt, und das meldet sich als fertig) */
	laedt = true;
	ns_an_ort_neu(gw);
	laedt = false;
}

/* gui.c-Kopie: Die Seite in `gw` ist fertig geladen */
void ns_design_geladen(struct gui_window *gw)
{
	if (lage.gw == gw) {
		struct rect r = { lage.x, lage.y, lage.x, lage.y };
		lage.gw = NULL;
		if (r.x0 != 0 || r.y0 != 0)
			guit->window->set_scroll(gw, &r);
	}
	ns_design_pruefen(gw);
}
