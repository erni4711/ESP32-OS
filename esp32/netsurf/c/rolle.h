/* ESP32-OS (H6): Die Seite rollt auf einer Rollfläche des Kerns
 * (kern/src/rollflaeche.rs, src/rolle.rs). Teil der gui.c-Kopie, hinter
 * struct browser_widget_s eingebunden.
 *
 * Solange der Finger schiebt oder der Schwung läuft, zeigt der Kern seinen
 * eigenen Ausschnitt der Seite (den Ring) statt des Fensterbilds. Der Browser
 * zeichnet nur die Streifen nach, die der Kern bestellt (ns_rolle_arbeit).
 * Das Fensterbild bleibt so lange stehen, wo es war; `scrolly` ist seine
 * Lage, wo die Seite wirklich steht, sagt ns_rolle_oben.
 *
 * Ändert sich etwas auf der Seite, holt der Ring die Zeilen neu
 * (fb_queue_redraw → ns_rolle_umleiten). Wird die Seite eine andere (Adresse,
 * Zoom, Tab, quer gerollt) oder versetzt der Browser sie selbst, endet der
 * Lauf und sie wird ganz gezeichnet (ns_rolle_vor_bild). */

/* src/rolle.rs */
extern void ns_rolle_melden(const int32_t w[11]);
extern int ns_rolle_lage(uint32_t seite, int oben);
extern int ns_rolle_versatz(void);
extern int ns_rolle_auftrag(int32_t aus[3]);
extern bool ns_rolle_abgeben(void);
extern bool ns_rolle_erneuern(int von, int bis);
extern void ns_rolle_inhalt(int hoehe);
extern bool ns_rolle_gefasst(uint32_t *finger, int *x, int *y);
extern void ns_rolle_selbst(void);
extern int ns_rolle_hoechstens(int inhalt, int sicht);
/* c/touch.c, c/tabs.c, scrollbar.c-Kopie, c/nativ.h */
uint32_t ns_seite_farbe(struct browser_window *bw);
bool ns_tab_liste_offen(void);
extern unsigned ns_rollbalken_senkrecht;
extern bool ns_rollbalken_pruefen;

static void fb_redraw(fbtk_widget_t *widget, struct browser_widget_s *bwidget, struct browser_window *bw);
static void fb_queue_redraw(struct fbtk_widget_s *widget, int x0, int y0, int x1, int y1);

/* So lange zeichnet der Browser am Stück Streifen; dann kommen auch der
 * Planer (Laden, Skripte) und die übrigen Ereignisse wieder dran */
#define NS_ROLLE_AM_STUECK_MS 100

static struct {
	struct gui_window *gw;	/* dessen Seite angemeldet ist; NULL: keine */
	uint32_t seite;		/* zählt mit jeder anderen Seite */
	/* woran eine andere Seite zu erkennen ist */
	const void *inhalt;
	float mass;
	int quer;
	int hb;			/* Höhe der Meldungsleiste über ihr */
	bool streifen;		/* ein Streifen wird gezeichnet */
	bool bild;		/* das Fensterbild wird gezeichnet */
	bool zwang;		/* … und zwar ganz (Ereignis 1) */
	bool lief;		/* seit dem letzten Fensterbild wurde gerollt */
	bool melden;		/* nach dem Zeichnen noch einmal anmelden */
	int von, bis;		/* Zeilen, die nach dem Einrasten noch fehlen */
	/* rollt unter dem Finger etwas in der Seite für sich? */
	uint32_t finger;
	bool innen;
} rolle = { .seite = 1 };

#ifdef ESP_PLATFORM
#include "esp_log.h"
#include "esp_timer.h"
static unsigned rolle_n;
static int64_t rolle_us, rolle_max_us;
#endif

/* Zeichnet der Browser gerade in einen Streifen (nicht ins Fenster)? */
bool ns_rolle_streift(void);
bool ns_rolle_streift(void)
{
	return rolle.streifen;
}

/* Bewegt sich die Seite in `gw` gerade? */
bool ns_rolle_laeuft(struct gui_window *gw);
bool ns_rolle_laeuft(struct gui_window *gw)
{
	return gw != NULL && gw == rolle.gw && ns_rolle_versatz() >= 0;
}

/* Zeigt `gw` eine andere Seite als die angemeldete? */
static bool ns_rolle_andere_seite(struct gui_window *gw)
{
	const struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	return gw != rolle.gw || rolle.inhalt != browser_window_get_content(gw->bw) || rolle.mass != browser_window_get_scale(gw->bw) || rolle.quer != b->scrollx;
}

/* Oberste sichtbare Zeile der Seite (ohne vorgemerktes Rollen) */
static int ns_rolle_oben(struct gui_window *gw, const struct browser_widget_s *b)
{
	int o = gw == rolle.gw ? ns_rolle_versatz() : -1;
	return o >= 0 ? o : b->scrolly;
}

/* Schreibmarke in der Seite: von ihrer Lage auf der Seite zu der im Fenster
 * (sonst wiche die Bildschirmtastatur einem Feld aus, das woanders liegt) */
void ns_rolle_marke(fbtk_widget_t *widget, int *x, int *y);
void ns_rolle_marke(fbtk_widget_t *widget, int *x, int *y)
{
	struct gui_window *gw = ns_tab_aktiv();
	const struct browser_widget_s *b;
	if (gw == NULL || widget != gw->browser)
		return;
	b = fbtk_get_userpw(widget);
	*x -= b->scrollx;
	*y -= ns_rolle_oben(gw, b);
}

/* Die Seite steht jetzt bei `o`; ein vorgemerktes Ziel bleibt */
static void ns_rolle_stand(struct gui_window *gw, struct browser_widget_s *b, int o)
{
	if (b->pan_required)
		b->pany -= o - b->scrolly;
	b->scrolly = o;
	fbtk_set_scroll_position(gw->vscroll, o);
}

/* Die ganze Seite ins Fensterbild zeichnen */
static void ns_rolle_neu(struct gui_window *gw)
{
	rolle.zwang = true;
	fb_queue_redraw(gw->browser, 0, 0, fbtk_get_width(gw->browser), fbtk_get_height(gw->browser));
}

/* Vor dem Versetzen: von dort aus, wo der Finger die Seite hingeschoben hat */
static void ns_rolle_abgleich(struct gui_window *gw)
{
	struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	int o;
	if (gw != rolle.gw || ns_rolle_andere_seite(gw))
		return;
	o = ns_rolle_lage(rolle.seite, b->scrolly);
	if (o != b->scrolly) {
		ns_rolle_stand(gw, b, o);
		ns_rolle_neu(gw);
	}
}

/* Zeilen `von..bis` der Seite sehen jetzt anders aus, und zu sehen ist der
 * Ring. Rastet er gerade ein, bleiben sie bis danach liegen (ns_rolle_takt) */
static void ns_rolle_veraltet(int von, int bis)
{
	if (ns_rolle_erneuern(von - rolle.hb, bis - rolle.hb))
		return;
	if (rolle.bis <= rolle.von) {
		rolle.von = von;
		rolle.bis = bis;
	} else {
		rolle.von = min(rolle.von, von);
		rolle.bis = max(rolle.bis, bis);
	}
}

/* fb_queue_redraw: Geht das den Ring an statt das Fensterbild? */
static bool ns_rolle_umleiten(fbtk_widget_t *widget, int x0, int y0, int x1, int y1)
{
	const struct browser_widget_s *b;
	if (rolle.gw == NULL || rolle.bild || rolle.zwang || widget != rolle.gw->browser || ns_rolle_versatz() < 0 || ns_rolle_andere_seite(rolle.gw))
		return false;
	b = fbtk_get_userpw(widget);
	if (x0 < fbtk_get_width(widget) && x1 > 0 && y0 < y1)
		ns_rolle_veraltet(y0 + b->scrolly, y1 + b->scrolly);
	return true;
}

/* Dasselbe für die ganze Seite */
static bool ns_rolle_ganz(struct gui_window *gw)
{
	if (gw != rolle.gw || rolle.zwang || ns_rolle_versatz() < 0 || ns_rolle_andere_seite(gw))
		return false;
	ns_rolle_veraltet(0, INT_MAX / 2);
	return true;
}

/* Die Seite ist jetzt `h` Zeilen hoch (sie lädt noch) */
static void ns_rolle_hoehe(struct gui_window *gw, int h)
{
	if (gw == rolle.gw && !ns_rolle_andere_seite(gw))
		ns_rolle_inhalt(h - rolle.hb);
}

/* Fensterbild gezeichnet: Der Kern erfährt, was es zeigt */
static void ns_rolle_anmelden(struct gui_window *gw)
{
	const struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	int b_sicht = fbtk_get_width(gw->browser), h = fbtk_get_height(gw->browser), breite, n;
	bool frei = gw == ns_tab_aktiv() && !ns_tab_liste_offen();
	int hb = ns_meldung_hoehe_bw(gw->bw);
	rolle.gw = gw;
	rolle.hb = hb;
	browser_window_get_extents(gw->bw, true, &breite, &n);
	/* (mehr als eine angebrochene Einheit über das Ende hinaus: Die Seite
	 * wurde kürzer) */
	if (b->scrolly + h > n + 3)
		n = b->scrolly + h;
	ns_rolle_melden((int32_t[11]){
		frei ? (int32_t)rolle.seite : 0,
		fbtk_get_absx(gw->browser), fbtk_get_absy(gw->browser) + hb, b_sicht, h - hb,
		frei ? n - hb : 0,
		hb, (int32_t)ns_seite_farbe(gw->bw), b->scrolly, breite, b->scrollx });
}

/* Vor dem Zeichnen ins Fensterbild: Lage abholen; war ein Ring zu sehen oder
 * ist die Seite eine andere, wird alles gezeichnet */
static void ns_rolle_vor_bild(struct gui_window *gw, struct browser_widget_s *b)
{
	bool alles = rolle.zwang || rolle.lief;
	int o, ziel = b->scrolly + b->pany;
	if (!ns_nativ_fenster(fbtk_get_nsfb(gw->browser)))
		return;
	rolle.bild = true;
	if (ns_rolle_andere_seite(gw)) {
		rolle.seite++;
		rolle.inhalt = browser_window_get_content(gw->bw);
		rolle.mass = browser_window_get_scale(gw->bw);
		rolle.gw = gw;
		alles = true;
	}
	alles |= ns_rolle_versatz() >= 0;
	o = ns_rolle_lage(rolle.seite, b->scrolly);
	if (o != b->scrolly) {
		ns_rolle_stand(gw, b, o);
		alles = true;
	}
	if (alles) {
		if (b->pan_required) {
			/* selbst versetzt: Damit ist der Lauf zu Ende */
			b->scrolly = ziel;
			b->scrollx += b->panx;
			b->panx = b->pany = 0;
			b->pan_required = false;
			ns_rolle_lage(rolle.seite, ziel);
		}
		fb_queue_redraw(gw->browser, 0, 0, fbtk_get_width(gw->browser), fbtk_get_height(gw->browser));
		rolle.von = rolle.bis = 0;
	}
}

static void ns_rolle_nach_bild(struct gui_window *gw)
{
	if (!rolle.bild)
		return;
	rolle.quer = ((const struct browser_widget_s *)fbtk_get_userpw(gw->browser))->scrollx;
	ns_rolle_anmelden(gw);
	rolle.bild = rolle.zwang = rolle.lief = false;
}

/* Hauptschleife, vor dem Zeichnen: was beim Einrasten liegen blieb */
static void ns_rolle_takt(void)
{
	const struct browser_widget_s *b;
	int von = rolle.von, bis = rolle.bis;
	if (rolle.gw == NULL || bis <= von || ns_rolle_versatz() >= 0)
		return;
	rolle.von = rolle.bis = 0;
	b = fbtk_get_userpw(rolle.gw->browser);
	von = max(von - b->scrolly, 0);
	bis = min(bis - b->scrolly, fbtk_get_height(rolle.gw->browser));
	if (von < bis)
		fb_queue_redraw(rolle.gw->browser, 0, von, fbtk_get_width(rolle.gw->browser), bis);
}

/* Die Tab-Liste liegt jetzt über der Seite (c/tabs.c): Darunter rollt nichts
 * mehr */
void ns_rolle_verdeckt(void);
void ns_rolle_verdeckt(void)
{
	if (rolle.gw == NULL)
		return;
	ns_rolle_abgleich(rolle.gw);
	rolle.melden = true;
}

/* Hauptschleife, nach dem Zeichnen */
static void ns_rolle_nachmelden(void)
{
	if (!rolle.melden)
		return;
	rolle.melden = false;
	if (rolle.gw != NULL && ns_nativ_fenster(fbtk_get_nsfb(rolle.gw->browser)))
		ns_rolle_anmelden(rolle.gw);
}

static void ns_rolle_fenster_weg(struct gui_window *gw)
{
	if (gw != rolle.gw)
		return;
	rolle.gw = NULL;
	rolle.von = rolle.bis = 0;
}

/* Rollt an der Stelle (x, y) der Fläche etwas in der Seite für sich
 * (Textfeld, Kasten mit overflow, Rahmen)? Der Gang durch den Box-Baum dauert
 * auf grossen Seiten am Board 40 ms: nur, wenn es so etwas gibt */
static bool ns_rolle_innen(struct gui_window *gw, int x, int y)
{
	const struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	bool innen;
	x -= fbtk_get_absx(gw->browser);
	y -= fbtk_get_absy(gw->browser);
	if (ns_rollbalken_senkrecht == 0 || x < 0 || y < 0)
		return false;
	ns_rollbalken_pruefen = true;
	innen = browser_window_scroll_at_point(gw->bw, x + b->scrollx, y + b->scrolly, 0, 1);
	ns_rollbalken_pruefen = false;
	return innen;
}

/* Quer bis `x`, höchstens bis an den Rand der Seite */
static void ns_rolle_nach_x(struct gui_window *gw, int x)
{
	struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	int breite, h;
	browser_window_get_extents(gw->bw, true, &breite, &h);
	x = max(min(x, breite - fbtk_get_width(gw->browser)), 0);
	if (x == b->scrollx + b->panx)
		return;
	b->panx = x - b->scrollx;
	b->pan_required = true;
	fbtk_request_redraw(gw->browser);
	fbtk_set_scroll_position(gw->hscroll, x);
}

/* Waagrecht gewischt: Ein Kasten unter dem Finger rollt, sonst die Seite.
 * (Gesucht wird nur zu Beginn des Wischs, wie beim Mausrad.) */
static void ns_rolle_quer(struct gui_window *gw, int px)
{
	static uint64_t zuletzt;
	static bool kasten;
	const struct browser_widget_s *b = fbtk_get_userpw(gw->browser);
	uint64_t jetzt;
	nsfb_bbox_t z;
	nsfb_cursor_loc_get(fbtk_get_nsfb(gw->browser), &z);
	if (z.y0 < fbtk_get_absy(gw->browser) || ns_tab_liste_offen())
		return;
	nsu_getmonotonic_ms(&jetzt);
	if (kasten || jetzt - zuletzt >= 300) {
		kasten = browser_window_scroll_at_point(gw->bw, z.x0 - fbtk_get_absx(gw->browser) + b->scrollx,
							z.y0 - fbtk_get_absy(gw->browser) + ns_rolle_oben(gw, b), px, 0);
	}
	zuletzt = jetzt;
	if (!kasten)
		ns_rolle_nach_x(gw, b->scrollx + b->panx + px);
}

/* Zeilen `von..bis` des Inhalts in den Streifen zeichnen, als stünde die
 * Seite bei `oben` */
static void ns_rolle_zeichnen(struct gui_window *gw, int oben, int von, int bis)
{
	struct browser_widget_s *b = fbtk_get_userpw(gw->browser), alt = *b;
	b->scrolly = oben;
	b->redraw_box = (bbox_t){ 0, von + rolle.hb - oben, fbtk_get_width(gw->browser), bis + rolle.hb - oben };
	rolle.streifen = true;
	fb_redraw(gw->browser, b, gw->bw);
	rolle.streifen = false;
	b->scrolly = alt.scrolly;
	/* was beim Zeichnen selbst als neu gemeldet wurde, ging an den Ring */
	b->redraw_box = alt.redraw_box;
	b->redraw_required = alt.redraw_required;
}

/* Ereignis 6: die bestellten Streifen zeichnen */
void ns_rolle_arbeit(void);
void ns_rolle_arbeit(void)
{
	struct gui_window *gw = rolle.gw;
	struct browser_widget_s *b;
	uint64_t ab, jetzt;
	uint32_t finger;
	int32_t a[3];
	int x, y;
	/* (eine andere Seite zeichnet gleich ns_rolle_vor_bild) */
	if (gw == NULL || rolle.bild || ns_rolle_andere_seite(gw))
		return;
	b = fbtk_get_userpw(gw->browser);
	if (ns_rolle_gefasst(&finger, &x, &y)) {
		if (finger != rolle.finger) {
			rolle.finger = finger;
			rolle.innen = ns_rolle_innen(gw, x, y);
		}
		if (rolle.innen) {
			ns_rolle_selbst();
			return;
		}
	}
	nsu_getmonotonic_ms(&ab);
	for (;;) {
		switch (ns_rolle_auftrag(a)) {
		case 1: {
#ifdef ESP_PLATFORM
			int64_t t0 = esp_timer_get_time(), t;
#endif
			rolle.lief = true;
			ns_rolle_zeichnen(gw, a[0], a[1], a[2]);
			if (ns_rolle_abgeben())
				return;
#ifdef ESP_PLATFORM
			t = esp_timer_get_time() - t0;
			rolle_n++;
			rolle_us += t;
			rolle_max_us = max(rolle_max_us, t);
#endif
			nsu_getmonotonic_ms(&jetzt);
			if (jetzt - ab >= NS_ROLLE_AM_STUECK_MS)
				return;
			break;
		}
		case 2: /* zur Ruhe gekommen; der Kern setzt das Bild ein */
			ns_rolle_stand(gw, b, a[0]);
			break;
		case 3: /* abgebrochen: Das Fensterbild gilt nicht mehr */
			ns_rolle_stand(gw, b, a[0]);
			ns_rolle_neu(gw);
			return;
		default:
			if (ns_rolle_versatz() >= 0)
				return;
			rolle.lief = false;
#ifdef ESP_PLATFORM
			if (rolle_n != 0)
				ESP_LOGI("ns_takt", "Rollen: %u Streifen, im Mittel %lld us, längster %lld us", rolle_n, (long long)(rolle_us / rolle_n), (long long)rolle_max_us);
			rolle_n = 0;
			rolle_us = rolle_max_us = 0;
#endif
			return;
		}
	}
}
