/* ESP32-OS, Browser B5 (Auftrag 13.9): Touch-Scrollen und Pinch-Zoom. Die
 * Seite selbst rollt der Kern (H6, c/rolle.h); hier kommt an, was der Browser
 * rollt: das Mausrad, Kästen und Textfelder in der Seite, und alles, wenn für
 * die Rollfläche der Platz fehlt.
 *
 * Die Fläche (am Board c/flaeche_esp32os.c, in den PC-Tests das
 * Eingabe-Skript in c/probe_lauf.c) meldet hier, was die Gesten des
 * Desktops liefern:
 * - Wischen: der Weg des Fingers in logischen Punkten (in den PC-Tests
 *   Schritte zu NS_SCROLL_SCHRITT Punkten). Er wird gesammelt;
 *   die Fläche schickt nur ein Mausrad-Ereignis, die gui.c-Kopie scrollt um
 *   alles Gesammelte. So folgt die Seite dem Finger 1:1, und Schritte, die
 *   während eines Neuzeichnens ankommen, werden zu einem einzigen Schieben
 *   zusammengefasst (das Frontend verschiebt den sichtbaren Teil und
 *   zeichnet nur den neuen Streifen).
 * - Waagrecht Wischen: ebenso, für Seiten und Kästen, die breiter sind als
 *   ihr Platz.
 * - Zwei Finger: Zoomfaktor (Tausendstel); die gui.c-Kopie wendet ihn nach
 *   jedem Ereignis-Durchlauf auf das Browserfenster an (0,5- bis 3-fach).
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

#include "netsurf/browser_window.h"
#include "netsurf/content.h"
#include "netsurf/plot_style.h"
#include "content/content.h"
#include "content/hlcache.h"
#include "html/private.h"
#include "desktop/browser_private.h"

#include "framebuffer/gui.h"
#include "framebuffer/schedule.h"

#include "aussehen.h"
#include "meldung.h"

struct gui_window *ns_tab_aktiv(void); /* c/tabs.c */

/* Fingerweg je Scrollschritt (desktop/src/gesten.rs, SCROLL_SCHRITT); die
 * Seite ist im selben logischen Massstab gezeichnet */
#define NS_SCROLL_SCHRITT 12

static int scroll_px, quer_px;
static double zoom_f = 1.0;
static bool zoom_neu;

void ns_touch_scroll_schritte(int schritte)
{
	scroll_px += schritte * NS_SCROLL_SCHRITT;
}

void ns_touch_scroll_px(int px)
{
	scroll_px += px;
}

/* gui.c-Kopie beim Mausrad-Ereignis: gesammelte Pixel (0 = echtes Mausrad,
 * dann gilt NetSurfs eigener Schritt) */
int ns_touch_scroll_nehmen(void)
{
	int r = scroll_px;
	scroll_px = 0;
	return r;
}

void ns_touch_quer_px(int px)
{
	quer_px += px;
}

int ns_touch_quer_nehmen(void)
{
	int r = quer_px;
	quer_px = 0;
	return r;
}

void ns_touch_zoom(double faktor)
{
	if (faktor > 0.0 && faktor != 1.0) {
		zoom_f *= faktor;
		zoom_neu = true;
	}
}

bool ns_touch_zoom_nehmen(double *faktor)
{
	if (!zoom_neu)
		return false;
	*faktor = zoom_f;
	zoom_f = 1.0;
	zoom_neu = false;
	return true;
}

/* Die Finger sind weg: Fast 100 % sind 100 % (mit zwei Fingern trifft das
 * niemand), und die Leiste nennt den Stand */
static void zoom_fertig(void *p)
{
	struct gui_window *gw = ns_tab_aktiv();
	char t[24];
	float s;
	(void)p;
	if (gw == NULL)
		return;
	s = browser_window_get_scale(gw->bw);
	if (s > 0.93f && s < 1.07f) {
		s = 1.0f;
		browser_window_set_scale(gw->bw, s, true);
	}
	snprintf(t, sizeof t, "Zoom %d %%", (int)(s * 100.0f + 0.5f));
	ns_meldung_kurz(gw, t);
}

/* gui.c-Kopie: Eben hat sich der Zoom geändert */
void ns_touch_zoom_neu(void)
{
	framebuffer_schedule(300, zoom_fertig, NULL);
}

/* Farbe hinter der Seite (0xRRGGBB): Sie steht am Rand, wenn der Finger über
 * das Ende hinaus zieht (c/rolle.h) */
uint32_t ns_seite_farbe(struct browser_window *bw)
{
	struct hlcache_handle *h = bw != NULL ? bw->current_content : NULL;
	colour c = NS_TRANSPARENT;
	if (h != NULL && content_get_type(h) == CONTENT_HTML)
		c = ((const html_content *)hlcache_handle_get_content(h))->background_colour;
	if (c == NS_TRANSPARENT)
		return 0xFFFFFF;
	return (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
}
