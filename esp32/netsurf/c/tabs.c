/* ESP32-OS (B8): Tabs für das Framebuffer-Frontend.
 *
 * Jedes Browserfenster des Kerns (struct gui_window) ist ein Tab; sichtbar
 * ist nur der aktive, die anderen sind ausgeblendet (fbtk_set_mapping).
 * Neue Tabs entstehen über „+ Neuer Tab“ in der Tab-Liste und über Links
 * mit target="_blank" (der Kern legt dann selbst ein Fenster an).
 *
 * Der Knopf mit der Zahl der Tabs öffnet die Liste: je Tab eine Zeile mit
 * Titel (antippen = dorthin wechseln) und „X“ (Tab schliessen), oben
 * „Neuer Tab“ und „Zurück“.
 *
 * Den Stern („Merken“) gibt es je Tab; sein Widget merkt sich diese Datei. */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "utils/log.h"
#include "utils/nsoption.h"
#include "utils/nsurl.h"
#include "netsurf/browser_window.h"
#include "netsurf/window.h"
#include "desktop/gui_internal.h"

#include <libnsfb.h>
#include <libnsfb_event.h>

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "framebuffer/schedule.h"

#include "aussehen.h"

#define MAX_TABS 16
/* höchstens so viele über „+ Neuer Tab“ – jede Seite braucht Heap */
#define NEU_HOECHSTENS 5
/* Zeile der Liste: so hoch, höchstens aber, dass alle Tabs samt Kopfzeile
 * hineinpassen (am Board 209 Punkte: mit fünf Tabs je 34) */
#define ZEILE_H 42
#define ZEILE_MIN 30
#define X_BREITE 44

extern struct gui_window *window_list;
extern fbtk_widget_t *fbtk;

static struct {
	struct gui_window *gw;
	fbtk_widget_t *merken;
} knoepfe[MAX_TABS];

void ns_startseite(struct browser_window *bw);

static struct gui_window *aktiv;
static fbtk_widget_t *liste;

static bool deutsch(void)
{
	const char *l = getenv("LANGUAGE");
	return l != NULL && strncmp(l, "de", 2) == 0;
}

static int anzahl(void)
{
	int n = 0;
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		n++;
	return n;
}

/* Stern eines Tabs merken (gui.c-Kopie) */
void ns_tab_stern_setzen(struct gui_window *gw, fbtk_widget_t *knopf)
{
	for (int i = 0; i < MAX_TABS; i++)
		if (knoepfe[i].gw == NULL || knoepfe[i].gw == gw) {
			knoepfe[i].gw = gw;
			knoepfe[i].merken = knopf;
			return;
		}
}

/* Stern neu zeichnen: Seite gemerkt, entfernt oder gewechselt */
void ns_merken_knopf_neu(void)
{
	for (int i = 0; i < MAX_TABS; i++)
		if (knoepfe[i].gw != NULL && knoepfe[i].merken != NULL)
			fbtk_request_redraw(knoepfe[i].merken);
}

int ns_tab_anzahl(void)
{
	return anzahl();
}

/* aktiver Tab (für Zoom, Knopftexte und Tests) */
struct gui_window *ns_tab_aktiv(void)
{
	return aktiv != NULL ? aktiv : window_list;
}

struct browser_window *ns_tab_bw(void)
{
	struct gui_window *g = ns_tab_aktiv();
	return g != NULL ? g->bw : NULL;
}

/* höchste Zahl gleichzeitiger Tabs (für Tests) */
static int hoechststand;

/* Zahl auf allen Tab-Knöpfen (gw->close) neu zeichnen */
static void knopftexte(void)
{
	if (anzahl() > hoechststand)
		hoechststand = anzahl();
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g->close != NULL)
			fbtk_request_redraw(g->close);
}

static void zeigen(struct gui_window *gw)
{
	aktiv = gw;
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g != gw)
			fbtk_set_mapping(g->window, false);
	if (gw != NULL) {
		fbtk_set_mapping(gw->window, true);
		fbtk_set_zorder(gw->window, -1000); /* ganz nach vorn */
		fbtk_request_redraw(gw->window);
		/* die Seite selbst neu zeichnen (fbtk zeichnet nur seine Widgets,
		 * NetSurf nur vorgemerkte Bereiche) */
		guit->window->invalidate(gw, NULL);
	}
}

/* gui_window_create (gui.c-Kopie), Z24: Die Grenze NEU_HOECHSTENS gilt
 * für jedes neue Fenster, auch aus target="_blank" und window.open (vorher
 * nur für „+ Neuer Tab“; ab dem 8. Tab fehlte die Zeile in der Liste, ab
 * dem 17. Knöpfe und Meldungsleiste). 1 = voll, kein Fenster anlegen –
 * NetSurf öffnet den Link dann im eigenen Tab (browser_window_find_target
 * fällt auf das aufrufende Fenster zurück). */
int ns_tab_voll(void)
{
	if (anzahl() < NEU_HOECHSTENS)
		return 0;
	NSLOG(netsurf, INFO, "kein weiterer Tab (höchstens %d)", NEU_HOECHSTENS);
	return 1;
}

/* gui_window_create (gui.c-Kopie): ein neues Fenster ist der neue Tab */
void ns_tab_neu(struct gui_window *gw)
{
	zeigen(gw);
	knopftexte();
}

/* gui_window_destroy (gui.c-Kopie), nachdem gw aus window_list ist */
void ns_tab_weg(struct gui_window *gw)
{
	for (int i = 0; i < MAX_TABS; i++)
		if (knoepfe[i].gw == gw)
			memset(&knoepfe[i], 0, sizeof knoepfe[i]);
	if (aktiv == gw || aktiv == NULL)
		zeigen(window_list);
	knopftexte();
}

/* --- Tab-Liste --------------------------------------------------------- */

static void liste_abbauen(void *p)
{
	(void)p;
	if (liste != NULL) {
		fbtk_destroy_widget(liste);
		liste = NULL;
	}
	if (aktiv != NULL)
		fbtk_request_redraw(aktiv->window);
}

/* aus einem Klick der Liste heraus: erst ausblenden, später abbauen */
static void liste_schliessen(void)
{
	if (liste != NULL)
		fbtk_set_mapping(liste, false);
	framebuffer_schedule(0, liste_abbauen, NULL);
}

static void liste_oeffnen(struct gui_window *gw);

static int wahl_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	(void)widget;
	if (cbi->event->type != NSFB_EVENT_KEY_UP)
		return 0;
	liste_schliessen();
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g == cbi->context)
			zeigen(g);
	return 1;
}

/* Startseite im Fenster `bw` zeigen */
void ns_startseite(struct browser_window *bw)
{
	const char *start = nsoption_charp(homepage_url);
	nsurl *url;
	if (start == NULL || start[0] == '\0')
		start = NETSURF_HOMEPAGE;
	if (nsurl_create(start, &url) == NSERROR_OK) {
		browser_window_navigate(bw, url, NULL, BW_NAVIGATE_HISTORY, NULL, NULL, NULL);
		nsurl_unref(url);
	}
}

static void tab_schliessen_spaeter(void *p)
{
	struct gui_window *gw = p;
	for (struct gui_window *g = window_list; g != NULL; g = g->next) {
		if (g != gw)
			continue;
		if (anzahl() > 1) {
			browser_window_destroy(gw->bw);
		} else {
			/* letzter Tab: bleibt, zeigt die Startseite */
			ns_startseite(gw->bw);
		}
		break;
	}
	if (window_list != NULL && anzahl() > 0)
		liste_oeffnen(ns_tab_aktiv());
}

static int x_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	(void)widget;
	if (cbi->event->type != NSFB_EVENT_KEY_UP)
		return 0;
	liste_schliessen();
	framebuffer_schedule(0, tab_schliessen_spaeter, cbi->context);
	return 1;
}

static void neu_spaeter(void *p)
{
	const char *start = nsoption_charp(homepage_url);
	nsurl *url;
	(void)p;
	if (start == NULL || start[0] == '\0')
		start = NETSURF_HOMEPAGE;
	if (nsurl_create(start, &url) == NSERROR_OK) {
		browser_window_create(BW_CREATE_HISTORY, url, NULL, NULL, NULL);
		nsurl_unref(url);
	}
}

/* Neuer Tab mit der Startseite (Menü) */
void ns_tab_oeffnen(void)
{
	if (anzahl() < NEU_HOECHSTENS)
		framebuffer_schedule(0, neu_spaeter, NULL);
}

static int neu_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	(void)widget;
	if (cbi->event->type != NSFB_EVENT_KEY_UP)
		return 0;
	liste_schliessen();
	if (anzahl() < NEU_HOECHSTENS)
		framebuffer_schedule(0, neu_spaeter, NULL);
	return 1;
}

static int zurueck_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	(void)widget;
	if (cbi->event->type != NSFB_EVENT_KEY_UP)
		return 0;
	liste_schliessen();
	return 1;
}

static void liste_oeffnen(struct gui_window *gw)
{
	int x, y, b, h, zh, zeile = 0;
	if (gw == NULL || liste != NULL)
		return;
	/* über dem Seitenbereich des aktiven Tabs */
	x = fbtk_get_absx(gw->browser);
	y = fbtk_get_absy(gw->browser);
	b = fbtk_get_width(gw->browser);
	h = fbtk_get_height(gw->browser);
	zh = (h - 4) / (anzahl() + 1);
	zh = zh > ZEILE_H ? ZEILE_H : zh < ZEILE_MIN ? ZEILE_MIN : zh;
	liste = fbtk_create_window(fbtk, x, y, b, h, FB_FRAME_COLOUR);
	if (liste == NULL)
		return;
	fbtk_set_handler(liste, FBTK_CBT_REDRAW, ns_grund_malen, NULL);
	{
		bool voll = anzahl() >= NEU_HOECHSTENS;
		const char *text = voll ? (deutsch() ? "Höchstens 5 Tabs" : "At most 5 tabs") : (deutsch() ? "Neuer Tab" : "New tab");
		ns_knopf_anlegen(liste, 6, 4, b / 2 - 10, zh - 4, NS_ART_KNOPF, voll ? NS_Z_KEINS : NS_Z_PLUS, text,
				 voll ? NS_ZU_AUS : 0, neu_klick, NULL, NULL);
		ns_knopf_anlegen(liste, b / 2 + 4, 4, b / 2 - 10, zh - 4, NS_ART_KNOPF, NS_Z_KEINS, deutsch() ? "Zurück" : "Back", 0,
				 zurueck_klick, NULL, NULL);
	}
	for (struct gui_window *g = window_list; g != NULL; g = g->next) {
		int zy = 4 + (++zeile) * zh;
		const char *titel = browser_window_get_title(g->bw);
		if (zy + zh > h)
			break;
		if (titel == NULL || titel[0] == '\0') {
			nsurl *u = browser_window_access_url(g->bw);
			titel = u != NULL ? nsurl_access(u) : "";
		}
		ns_knopf_anlegen(liste, 6, zy, b - X_BREITE - 16, zh - 2, NS_ART_ZEILE, NS_Z_KEINS, titel,
				 g == ns_tab_aktiv() ? NS_ZU_GEWAEHLT : 0, wahl_klick, g, NULL);
		ns_knopf_anlegen(liste, b - X_BREITE - 6, zy, X_BREITE, zh - 2, NS_ART_RUND, NS_Z_ZU, NULL, 0, x_klick, g, NULL);
	}
	fbtk_set_zorder(liste, -1000);
	fbtk_set_mapping(liste, true);
	fbtk_request_redraw(liste);
}

/* Knopf mit der Zahl der Tabs */
int ns_tabs_klick(fbtk_widget_t *widget, fbtk_callback_info *cbi)
{
	(void)widget;
	if (cbi->event->type != NSFB_EVENT_KEY_UP)
		return 0;
	if (liste != NULL)
		liste_schliessen();
	else
		liste_oeffnen(cbi->context);
	return 1;
}

/* für Tests: höchste Zahl gleichzeitiger Tabs seit dem letzten Abholen */
int ns_tabs_hoechststand(void)
{
	int h = hoechststand;
	hoechststand = 0;
	return h;
}
