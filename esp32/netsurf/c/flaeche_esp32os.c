/* ESP32-OS, B1: libnsfb-Fläche „esp32os“ und Einstieg des Programms.
 *
 * NetSurf (Framebuffer-Frontend, unverändert) zeichnet im Format RGB565 –
 * dem Format der Anzeige – direkt in das Bild eines Fensters über die ganze
 * Arbeitsfläche (ohne Taskleiste), in echten Displaypunkten (H4,
 * c/nativ.c). Ereignisse des Kerns (Funktion 23) übersetzt die Fläche:
 * Neuzeichnen, Maus/Touch → Bewegung + Taste 1, Mausrad → Tasten 4/5,
 * Tasten → nsfb-Tastencodes, Schliessen → Beenden.
 * Nur 32 Bit (Kern-Systemaufrufe über die native ksys.h).
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* direkt (nicht über den Suchpfad: kolibri/include hätte auch ein
 * KolibriOS-sys/socket.h, das gui.c fälschlich fände) */
#include "../../kolibri/include/sys/ksys.h"

#include <nsutils/time.h>
#include <libnsfb.h>
#include <libnsfb_plot.h>
#include <libnsfb_event.h>
#include "nsfb.h"
#include "surface.h"
#include "plot.h"

#include "nativ.h"

int netsurf_fb_main(int argc, char **argv);

/* Stil: skinned (3); X-Bits Titel (1), Koordinaten im Arbeitsbereich (2),
 * Arbeitsbereich nicht füllen (4) */
#define STIL 0x73
#define TITEL "Browser"

static int fx, fy, fw, fh;	/* Fenster (aussen) */
static bool zu;			/* Schliessen gedrückt */
static bool vom_rand;		/* Z100: vom Rand gewischt, noch nicht gemeldet */
void ns_ende_schritt(const char *was);
void ns_fenster_entfernen(void);
extern void (*ns_zwischen)(void); /* c/spaet.c */
extern bool ns_geht_zu;
static uint32_t knoepfe;	/* letzter Stand der Maustasten */
static int mx = -1, my = -1;	/* letzte Mausposition im Arbeitsbereich */
/* Warteschlange: ein Kern-Ereignis kann mehrere nsfb-Ereignisse ergeben */
static nsfb_event_t schlange[16];
static int s_anfang, s_ende;

static void einreihen(enum nsfb_event_type_e typ, int wert)
{
	int n = (s_ende + 1) % (int)(sizeof schlange / sizeof schlange[0]);
	if (n == s_anfang)
		return; /* voll: Ereignis verwerfen */
	memset(&schlange[s_ende], 0, sizeof schlange[0]);
	schlange[s_ende].type = typ;
	schlange[s_ende].value.keycode = wert;
	s_ende = n;
}

static void bewegung(int x, int y)
{
	int n = (s_ende + 1) % (int)(sizeof schlange / sizeof schlange[0]);
	if (n == s_anfang)
		return;
	memset(&schlange[s_ende], 0, sizeof schlange[0]);
	schlange[s_ende].type = NSFB_EVENT_MOVE_ABSOLUTE;
	schlange[s_ende].value.vector.x = x;
	schlange[s_ende].value.vector.y = y;
	schlange[s_ende].value.vector.z = 0;
	s_ende = n;
}

/* Behandelt NetSurf gerade einen Tipp? Setzt er die Schreibmarke, kommt eine
 * von Hand ausgeblendete Bildschirmtastatur wieder (netsurf/src/lib.rs) */
bool ns_getippt;

static bool holen(nsfb_event_t *e)
{
	ns_getippt = false;
	if (s_anfang == s_ende)
		return false;
	*e = schlange[s_anfang];
	s_anfang = (s_anfang + 1) % (int)(sizeof schlange / sizeof schlange[0]);
	ns_getippt = (e->type == NSFB_EVENT_KEY_DOWN || e->type == NSFB_EVENT_KEY_UP) && e->value.keycode == NSFB_KEY_MOUSE_1;
	return true;
}

/* Arbeitsfläche des Bildschirms ohne Taskleiste (Funktion 48.5) */
static void arbeitsflaeche(int *x, int *y, int *w, int *h)
{
	ksys_regs_t r = { 0 };
	r.eax = 48;
	r.ebx = 5;
	kos_syscall(&r);
	*x = (int)(r.eax >> 16);
	*w = (int)(r.eax & 0xFFFF) - *x + 1;
	*y = (int)(r.ebx >> 16);
	*h = (int)(r.ebx & 0xFFFF) - *y + 1;
}

extern void ns_alles_neu(void);	       /* gui.c-Kopie (build.rs) */
struct gui_window *ns_tab_aktiv(void);	       /* c/tabs.c */
void ns_design_pruefen(struct gui_window *gw); /* c/design.c */
extern void ns_zurueck_melden(int an); /* src/aussehen.rs (Z100) */
extern void ns_fenster_leihen(ns_zug_fn f, void *pw); /* src/aussehen.rs (H4) */

/* Funktion 12: 3 = Zeichnen beginnt (Knöpfe bleiben), 2 = fertig */
static void takt_zeichnen(uint32_t was)
{
	ksys_regs_t r = { 0 };
	r.eax = 12;
	r.ebx = was;
	kos_syscall(&r);
}

/* Zwischen dem ersten Zeichenschritt eines Durchlaufs und ns_bild_fertig
 * zeigt die Anzeige das Fenster noch nicht – sonst sähe man beim Scrollen
 * den Teil verschoben, dem der neue Streifen noch fehlt */
static bool bild_offen;
#ifdef ESP_PLATFORM
#include "esp_timer.h"
static bool takt_bild;	       /* seit dem letzten takt() gezeichnet */
static int64_t takt_bild_zeit; /* letztes Bild */
#endif

/* Fenster neu anlegen. Fertig ist es erst mit der Seite (ns_bild_fertig):
 * Was bis dahin nicht wieder angemeldet ist, rollt nicht mehr (c/rolle.h) */
static void fenster_zeichnen(void)
{
	_ksys_start_draw();
	_ksys_create_window((uint32_t)fx, (uint32_t)fy, (uint32_t)fw, (uint32_t)fh, TITEL, 0xFFFFFF, STIL);
	ns_zurueck_melden(-1);
	bild_offen = true;
}

/* c/rolle.h */
bool ns_rolle_streift(void);
void ns_rolle_arbeit(void);

static void leihen(ns_zug_fn f, void *pw)
{
	if (!bild_offen && !ns_rolle_streift()) {
		bild_offen = true;
		takt_zeichnen(3);
	}
	if (f != NULL)
		ns_fenster_leihen(f, pw);
}

static void fertig(void)
{
	if (!bild_offen)
		return;
	bild_offen = false;
	takt_zeichnen(2);
#ifdef ESP_PLATFORM
	takt_bild = true;
	takt_bild_zeit = esp_timer_get_time();
#endif
}

/* libnsfbs Zeichenfunktionen wählen, davor c/nativ.c setzen */
static void zeichner_waehlen(nsfb_t *nsfb)
{
	select_plotters(nsfb);
	ns_nativ_einrichten(nsfb, leihen, fertig);
	fertig();
}

static int e_defaults(nsfb_t *nsfb)
{
	nsfb->width = 640;
	nsfb->height = 360;
	nsfb->format = NSFB_FMT_RGB565;
	nsfb->bpp = 16;
	zeichner_waehlen(nsfb);
	return 0;
}


/* Fenster anlegen (vor NetSurf, damit das Frontend die echte Grösse als
 * -w/-h bekommt) und Grösse des Arbeitsbereichs vom Kern (Funktion 9) */
static void fenster_anlegen(int *breite, int *hoehe)
{
	ksys_thread_t info;
	ksys_regs_t r = { 0 };
	int i, schirm_h;
	/* Die Taskleiste trägt ihre Höhe erst nach ihrem Start ein (Funktion
	 * 48.6). Startet der Browser direkt nach dem Booten, wartet er bis zu
	 * 3 s darauf – sonst läge der untere Fensterrand hinter der Leiste
	 * (das Framebuffer-Frontend kann seine Grösse danach nicht ändern). */
	r.eax = 14;
	kos_syscall(&r);
	schirm_h = (int)(r.eax & 0xFFFF) + 1;
	arbeitsflaeche(&fx, &fy, &fw, &fh);
	for (i = 0; i < 30 && fy + fh >= schirm_h; i++) {
		_ksys_delay(10);
		arbeitsflaeche(&fx, &fy, &fw, &fh);
	}
	_ksys_set_event_mask(KSYS_EVM_REDRAW | KSYS_EVM_KEY | KSYS_EVM_BUTTON | KSYS_EVM_MOUSE);
	_ksys_set_key_input_mode(KSYS_KEY_INPUT_MODE_ASCII);
	_ksys_start_draw();
	_ksys_create_window((uint32_t)fx, (uint32_t)fy, (uint32_t)fw, (uint32_t)fh, TITEL, 0xFFFFFF, STIL);
	_ksys_end_draw();
	memset(&info, 0, sizeof info);
	_ksys_thread_info(&info, -1);
	*breite = info.clientwidth > 0 ? info.clientwidth : 640;
	*hoehe = info.clientheight > 0 ? info.clientheight : 360;
}

/* Ein Knopf des Fensters: Kreuz oder Wischen vom Rand */
static void knopf_holen(void)
{
	uint32_t id = _ksys_get_button();
	if (id == 90)
		vom_rand = true;
	if (id == 1 && !zu) {
		zu = ns_geht_zu = true; /* Schliessen-Knopf */
		ns_ende_schritt(NULL);
		/* Fenster gleich weg: das Sichern danach dauert (bis 4,7 s) */
		ns_fenster_entfernen();
	}
}

/* K350: Mitten in langer Arbeit gerufen (ns_zwischendurch). Eine Seite neu
 * anzuordnen dauert am Board bis 1,1 s, und so lange blieb das Fenster nach
 * dem Tipp auf das Kreuz stehen. Nur dieser Knopf: Alles andere könnte
 * ändern, was gerade in Arbeit ist. */
static void kreuz_pruefen(void)
{
	static uint64_t zuletzt;
	uint64_t jetzt;
	nsu_getmonotonic_ms(&jetzt);
	if (zu || jetzt - zuletzt < 20)
		return;
	zuletzt = jetzt;
	knopf_holen();
}

static int e_initialise(nsfb_t *nsfb)
{
	/* nsfb->width/height: vom Frontend (-w/-h = Arbeitsbereich) */
	nsfb->ptr = NULL;
	nsfb->format = NSFB_FMT_RGB565;
	nsfb->bpp = 16;
	zeichner_waehlen(nsfb);
	zu = ns_geht_zu = vom_rand = false;
	ns_zwischen = kreuz_pruefen;
	knoepfe = 0;
	s_anfang = s_ende = 0;
	fenster_zeichnen();
	fertig();
	return 0;
}

static int e_finalise(nsfb_t *nsfb)
{
	(void)nsfb;
	fertig();
	ns_nativ_einrichten(NULL, NULL, NULL);
	return 0;
}

static int e_geometry(nsfb_t *nsfb, int width, int height, enum nsfb_format_e format)
{
	/* Grösse vom Frontend (= Arbeitsbereich); Format bleibt RGB565 (das
	 * Format der Anzeige) */
	(void)format;
	if (width > 0)
		nsfb->width = width;
	if (height > 0)
		nsfb->height = height;
	nsfb->format = NSFB_FMT_RGB565;
	nsfb->bpp = 16;
	zeichner_waehlen(nsfb);
	return 0;
}

/* KolibriOS-Tastencode (ASCII-Modus) → nsfb */
/* netsurf/src/lib.rs: Zeichen der Kodierung cp866 als Unicode */
uint32_t ns_cp866_zu_uni(uint8_t c);

static int taste_nsfb(uint8_t c)
{
	switch (c) {
	case 8: return NSFB_KEY_BACKSPACE;
	case 9: return NSFB_KEY_TAB;
	case 13: return NSFB_KEY_RETURN;
	case 27: return NSFB_KEY_ESCAPE;
	case 0xB0: return NSFB_KEY_LEFT;
	case 0xB1: return NSFB_KEY_DOWN;
	case 0xB2: return NSFB_KEY_UP;
	case 0xB3: return NSFB_KEY_RIGHT;
	case 0xB4: return NSFB_KEY_HOME;
	case 0xB5: return NSFB_KEY_END;
	case 0xB6: return NSFB_KEY_DELETE;
	case 0xB7: return NSFB_KEY_PAGEDOWN;
	case 0xB8: return NSFB_KEY_PAGEUP;
	default:
		/* B8: Zeichen als Unicode-Code ab 0x10000 (fbtk_event.c-Kopie
		 * reicht sie durch) – nsfb hat keine Codes für Grossbuchstaben,
		 * Umlaute, „%“, „{|}~“; cp866 über die Tabelle des Kerns */
		if (c >= 32 && c < 127)
			return 0x10000 + c;
		if (c >= 128)
			return 0x10000 + (int)ns_cp866_zu_uni(c);
		return -1;
	}
}

/* Eine Maustaste nachführen: `bit` im Zustand, Ereignis-Bits von 37.3
 * (gedrückt bei bit << 8, losgelassen bei bit << 16). Ein kurzes Tippen, das
 * schon vorbei ist, wenn der Browser liest (Layout dauert), kommt so trotzdem
 * als Drücken + Loslassen an. Gehalten ohne Drücken galt einem anderen
 * Fenster: Ein Tipp neben das Menü schliesst nur dieses. */
static void taste_nachfuehren(uint32_t e, uint32_t bit, int taste)
{
	bool unten = (knoepfe & bit) != 0;
	bool jetzt = (e & bit) != 0;
	bool gedrueckt = (e & (bit << 8)) != 0, los = (e & (bit << 16)) != 0;
	if (unten) {
		if (los) {
			einreihen(NSFB_EVENT_KEY_UP, taste);
			unten = false;
		}
		if (gedrueckt && !unten) {
			einreihen(NSFB_EVENT_KEY_DOWN, taste);
			unten = true;
		}
	} else {
		if (gedrueckt) {
			einreihen(NSFB_EVENT_KEY_DOWN, taste);
			unten = true;
		}
		if (los && unten) {
			einreihen(NSFB_EVENT_KEY_UP, taste);
			unten = false;
		}
	}
	if (unten != jetzt && (unten || gedrueckt)) {
		einreihen(jetzt ? NSFB_EVENT_KEY_DOWN : NSFB_EVENT_KEY_UP, taste);
		unten = jetzt;
	}
	knoepfe = unten ? knoepfe | bit : knoepfe & ~bit;
}

/* netsurf/src/lib.rs (B8): Lage des letzten Drückens (Arbeitsbereich) */
bool ns_druck_lage_holen(int *x, int *y);
/* src/rolle.rs: gewischt oder am Rad gedreht, in Punkten */
void ns_rollen_holen(int *dx, int *dy);
/* c/touch.c (B5) */
void ns_touch_scroll_px(int px);
void ns_touch_quer_px(int px);
void ns_touch_zoom(double faktor);
/* netsurf/src/lib.rs: Zoom-Geste des Kerns (Tausendstel, Mitte) */
void ns_zoom_holen(uint32_t *faktor, int *x, int *y);
#ifdef ESP_PLATFORM
static int takt_scroll;
static int wisch_neu; /* Punkte seit dem letzten takt() */
#endif

/* Mitte des Knopfs „Zurück“ in der Werkzeugleiste */
#define NS_ZURUECK_X 22
#define NS_ZURUECK_Y 20

static void maus(void)
{
	ksys_pos_t p = _ksys_get_mouse_pos(KSYS_MOUSE_WINDOW_POS), s = _ksys_get_mouse_pos(KSYS_MOUSE_SCREEN_POS);
	uint32_t e = _ksys_get_mouse_eventstate();
	/* Rückt das Fenster noch während des Tipps hoch (Bildschirmtastatur), hat
	 * sich der Finger nicht bewegt: Aus dem Tipp würde sonst Markieren */
	static int oben;
	if (knoepfe == 0 || (e & (1u << 8)))
		oben = s.y - p.y;
	p.y = s.y - oben;
	int dx, dy;
	ns_rollen_holen(&dx, &dy);
	/* B8: neu gedrückt? Erst an die Stelle des Drückens (der Kern merkt sie
	 * sich), dann drücken, dann weiter zur jetzigen Lage – sonst begänne
	 * Markieren (Halten, dann Ziehen) dort, wo der Finger beim Abfragen
	 * schon ist */
	if (e & (1u << 8)) {
		int x, y;
		if (ns_druck_lage_holen(&x, &y) && (x != mx || y != my)) {
			mx = x;
			my = y;
			bewegung(mx, my);
		}
	}
	if (p.x != mx || p.y != my) {
		/* Lage nach dem Drücken erst nach der Taste */
		if (!(e & (1u << 8))) {
			mx = p.x;
			my = p.y;
			bewegung(mx, my);
		}
	}
	taste_nachfuehren(e, 1, NSFB_KEY_MOUSE_1);
	if (p.x != mx || p.y != my) {
		mx = p.x;
		my = p.y;
		bewegung(mx, my);
	}
	taste_nachfuehren(e, 2, NSFB_KEY_MOUSE_3);
	/* B5: was nicht der Kern rollt, sammeln (c/touch.c) und nur ein
	 * Mausrad-Ereignis schicken – die gui.c-Kopie scrollt um alles
	 * Gesammelte, auch was während des Neuzeichnens dazukam */
	if (abs(dx) > abs(dy)) {
		ns_touch_quer_px(dx);
	} else if (dy != 0) {
		int t = dy < 0 ? NSFB_KEY_MOUSE_4 : NSFB_KEY_MOUSE_5;
		ns_touch_scroll_px(dy);
		einreihen(NSFB_EVENT_KEY_DOWN, t);
		einreihen(NSFB_EVENT_KEY_UP, t);
#ifdef ESP_PLATFORM
		takt_scroll += dy;
		wisch_neu += dy;
#endif
	}
	/* B5: Pinch-Zoom der Desktop-Gesten (Faktor in Tausendstel) */
	{
		uint32_t f;
		int zx, zy;
		ns_zoom_holen(&f, &zx, &zy);
		if (f != 1000 && f != 0)
			ns_touch_zoom((double)f / 1000.0);
	}
}

#ifdef ESP_PLATFORM
/* Board: alle 5 s eine Zeile, wie viel der Browser rechnet und wie lange
 * er auf Ereignisse wartet (Messung zu B2: langsame Seiten) */
#include "esp_log.h"
static int64_t takt_start, takt_warten;
static unsigned takt_runden, takt_bilder;
void ns_heap_stand_kb(uint32_t *belegt, uint32_t *spitze);
/* Q3 (c/css_luecken.c): nicht verstandene CSS-Deklarationen */
unsigned ns_css_luecken_stand(void);
unsigned ns_css_luecken_text(char *aus, size_t max, unsigned anzahl);
void ns_css_vorbereitung_stand(unsigned *variablen, unsigned *ersetzt, unsigned *unbekannt, unsigned *calc,
			       unsigned *farben, unsigned *logisch);
void ns_css_y3_stand(unsigned *radius_n, unsigned *schatten_n, unsigned *grid_n, unsigned *verworfen_n);
static unsigned css_stand_gemeldet;
void ns_llcache_stand(uint32_t *groesse, uint32_t *grenze, uint32_t *frei);
void ns_bild_cache_stand(uint32_t *werte);
void ns_spaet_stand(uint32_t *gemerkt, uint32_t *geholt, uint32_t *ausgelassen);
extern unsigned ns_hlcache_verlassen; /* hlcache.c-Kopie (Y1) */
extern unsigned ns_abruf_aktiv(void);   /* c/abruf.c (Y2) */

/* B5: Bilder je Wischbewegung – vom ersten Scrollschritt bis zum letzten
 * Bild danach; eine Bewegung endet 300 ms nach dem letzten Scrollschritt */
static int64_t wisch_start, wisch_letzter_schritt, wisch_letztes_bild;
static unsigned wisch_bilder;
static int wisch_schritte;

/* gui.c-Kopie (build.rs): Zeiten je Bild beim Zeichnen */
extern int64_t ns_mess_kopie_us, ns_mess_seite_us, ns_mess_ausgabe_us;
extern int64_t ns_mess_planer_us, ns_mess_zeichnen_us, ns_mess_scroll_us;
extern unsigned ns_mess_seite_n, ns_mess_seite_px;
/* netsurf/src/lib.rs: Zeichenaufrufe des Kerns (Warten auf die Sperre,
 * Arbeit darin, Anzahl) seit dem letzten Abholen */
void ns_kern_zeichnen_messung(uint32_t *warten, uint32_t *arbeit, uint32_t *aufrufe);

/* einmal beim Start: wie schnell ist ein grosses memmove im PSRAM? */
static void speicher_messen(void)
{
	size_t n = 630 * 210 * 2;
	uint8_t *p = malloc(n + 4096);
	if (p == NULL)
		return;
	memset(p, 0x55, n + 4096);
	int64_t t0 = esp_timer_get_time();
	memmove(p, p + 2 * 630 * 20, n - 2 * 630 * 20);
	int64_t t1 = esp_timer_get_time();
	memmove(p + 2 * 630 * 20, p, n - 2 * 630 * 20);
	int64_t t2 = esp_timer_get_time();
	memcpy(p, p + n / 2, n / 2);
	int64_t t3 = esp_timer_get_time();
	ESP_LOGI("ns_takt", "Speicher: memmove %u KB vor %lld us, zurück %lld us, memcpy %u KB %lld us",
		 (unsigned)((n - 2 * 630 * 20) / 1024), (long long)(t1 - t0), (long long)(t2 - t1),
		 (unsigned)(n / 2048), (long long)(t3 - t2));
	free(p);
}

static void wischen_abschliessen(void);

static void wischen_messen(int64_t jetzt, bool bild)
{
	/* Bild zuerst: es gehört zu einer schon laufenden Bewegung */
	if (bild && wisch_start != 0) {
		wisch_bilder++;
		wisch_letztes_bild = takt_bild_zeit;
	}
	/* eine Bewegung endet 300 ms nach ihrem letzten Schritt – auch wenn der
	 * Browser so lange schlief und erst der nächste Schritt ihn weckt */
	if (wisch_start != 0 && jetzt - wisch_letzter_schritt >= 300000)
		wischen_abschliessen();
	if (wisch_neu != 0) {
		if (wisch_start == 0) {
			wisch_start = jetzt;
			wisch_letztes_bild = jetzt;
			wisch_bilder = 0;
			wisch_schritte = 0;
			ns_mess_kopie_us = ns_mess_seite_us = ns_mess_ausgabe_us = 0;
			ns_mess_planer_us = ns_mess_zeichnen_us = ns_mess_scroll_us = 0;
			ns_mess_seite_n = ns_mess_seite_px = 0;
			{
				uint32_t w, a, n;
				ns_kern_zeichnen_messung(&w, &a, &n);
			}
		}
		wisch_schritte += wisch_neu;
		wisch_neu = 0;
		wisch_letzter_schritt = jetzt;
	}
	if (wisch_start != 0 && jetzt - wisch_letzter_schritt >= 300000)
		wischen_abschliessen();
}

static void wischen_abschliessen(void)
{
	{
		int64_t dauer_ms = (wisch_letztes_bild - wisch_start) / 1000;
		if (dauer_ms < 1)
			dauer_ms = 1;
		ESP_LOGI("ns_takt", "Wischen (ohne Rollfläche): %d Punkte, %u Bilder in %lld ms (%u.%u Bilder/s)", wisch_schritte,
			 wisch_bilder, (long long)dauer_ms, (unsigned)(wisch_bilder * 1000 / dauer_ms),
			 (unsigned)(wisch_bilder * 10000 / dauer_ms % 10));
		ESP_LOGI("ns_takt",
			 "Wischen je Bild: Verschieben %lld us, Seite %lld us (%u Bereiche, %u px), Ausgabe %lld us",
			 (long long)(ns_mess_kopie_us / (wisch_bilder ? wisch_bilder : 1)),
			 (long long)(ns_mess_seite_us / (wisch_bilder ? wisch_bilder : 1)), ns_mess_seite_n,
			 ns_mess_seite_px / (wisch_bilder ? wisch_bilder : 1),
			 (long long)(ns_mess_ausgabe_us / (wisch_bilder ? wisch_bilder : 1)));
		{
			uint32_t w, a, n;
			ns_kern_zeichnen_messung(&w, &a, &n);
			ESP_LOGI("ns_takt", "Wischen Kern: %u Zeichenaufrufe, Sperre warten %u us, Arbeit %u us (Summe)", n, w,
				 a);
			ESP_LOGI("ns_takt", "Wischen Hauptschleife (Summe): Planer %lld us, Scrollen %lld us, fbtk_redraw %lld us",
				 (long long)ns_mess_planer_us, (long long)ns_mess_scroll_us, (long long)ns_mess_zeichnen_us);
		}
		wisch_start = 0;
	}
}

static void takt(int64_t warten_us)
{
	int64_t jetzt = esp_timer_get_time();
	if (takt_start == 0) {
		takt_start = jetzt;
		speicher_messen();
	}
	takt_warten += warten_us;
	takt_runden++;
	wischen_messen(jetzt, takt_bild);
	if (takt_bild) {
		takt_bilder++;
		takt_bild = false;
	}
	if (jetzt - takt_start >= 5000000) {
		uint32_t belegt, spitze, cache, grenze, frei;
		ns_heap_stand_kb(&belegt, &spitze);
		ns_llcache_stand(&cache, &grenze, &frei);
		int64_t dauer_ms = (jetzt - takt_start) / 1000;
		ESP_LOGI("ns_takt",
			 "%u Runden, Arbeit %lld ms, Warten %lld ms, %u Bilder (%u.%u/s), Scroll %d Punkte, Heap %u KB "
			 "(Spitze %u KB), Cache %u KB (freigebbar %u KB, Grenze %u KB)",
			 takt_runden, (long long)((jetzt - takt_start - takt_warten) / 1000), (long long)(takt_warten / 1000),
			 takt_bilder, (unsigned)(takt_bilder * 1000 / dauer_ms), (unsigned)(takt_bilder * 10000 / dauer_ms % 10),
			 takt_scroll, (unsigned)belegt, (unsigned)spitze, (unsigned)(cache / 1024), (unsigned)(frei / 1024),
			 (unsigned)(grenze / 1024));
		{
			/* Y1: dekodierte Bilder (image_cache-Kopie, Grenze NS_BILD_CACHE) */
			uint32_t w[7], sg, sh, sa;
			ns_bild_cache_stand(w);
			ns_spaet_stand(&sg, &sh, &sa);
			ESP_LOGI("ns_takt",
				 "Bilder %u KB in %u Bitmaps (Grenze %u KB, Spitze %u KB), verworfen %u, Neuversuche %u; "
				 "spät %u gemerkt, %u geholt; %u ausgelassen (Speicher knapp); %u verlassene Seiten freigegeben; %u Abrufe laufen",
				 (unsigned)(w[0] / 1024), (unsigned)w[3], (unsigned)(w[1] / 1024), (unsigned)(w[2] / 1024),
				 (unsigned)w[5], (unsigned)w[6], (unsigned)sg, (unsigned)sh, (unsigned)sa,
				 ns_hlcache_verlassen, ns_abruf_aktiv());
		}
		if (ns_css_luecken_stand() != css_stand_gemeldet) {
			static char css_text[640];
			unsigned arten = ns_css_luecken_text(css_text, sizeof css_text, 25);
			css_stand_gemeldet = ns_css_luecken_stand();
			ESP_LOGI("ns_css", "Lücken (%u Arten, %u Meldungen): %s", arten, css_stand_gemeldet, css_text);
			{
				unsigned v, e, u, c, f, l;
				ns_css_vorbereitung_stand(&v, &e, &u, &c, &f, &l);
				ESP_LOGI("ns_css", "Vorbereitet: %u Variablen, var() %u ersetzt / %u unbekannt, calc() %u, Farben %u, logisch %u",
					 v, e, u, c, f, l);
			}
			{
				unsigned r, s, g, w;
				ns_css_y3_stand(&r, &s, &g, &w);
				ESP_LOGI("ns_css", "Y3: border-radius %u, box-shadow %u, Grid-Spalten %u, Hilfseigenschaften verworfen %u",
					 r, s, g, w);
			}
		}
		takt_start = jetzt;
		takt_warten = 0;
		takt_runden = 0;
		takt_bilder = 0;
		takt_scroll = 0;
	}
}
#endif

void ns_notreserve_takt(void); /* c/spaet.c (Y2) */
void ns_ohne_js_takt(void);    /* c/ohne_js.c (Y2) */
int ns_ohne_js_schlaf(int timeout);
bool ns_wunsch_takt(void);     /* c/tabs.c */

static bool e_input(nsfb_t *nsfb, nsfb_event_t *event, int timeout)
{
	uint32_t ev;
	(void)nsfb;
	/* Y2: Notreserve prüfen bzw. wieder anlegen; Neuladen ohne JavaScript
	 * (ohne Scheduler, siehe c/ohne_js.c) */
	ns_notreserve_takt();
	ns_ohne_js_takt();
	if (vom_rand) {
		/* auf „Zurück“ tippen */
		vom_rand = false;
		bewegung(NS_ZURUECK_X, NS_ZURUECK_Y);
		einreihen(NSFB_EVENT_KEY_DOWN, NSFB_KEY_MOUSE_1);
		einreihen(NSFB_EVENT_KEY_UP, NSFB_KEY_MOUSE_1);
	}
	if (holen(event))
		return true;
	if (ns_wunsch_takt())
		return false;
	if (zu) {
		event->type = NSFB_EVENT_CONTROL;
		event->value.controlcode = NSFB_CONTROL_QUIT;
		return true;
	}
	timeout = ns_ohne_js_schlaf(timeout);
	if (knoepfe != 0 && (timeout < 0 || timeout > 50))
		timeout = 50;
	/* timeout in ms (< 0: unbegrenzt); Funktion 23 zählt in 1/100 s */
	/* 0: nur nachsehen (Funktion 11) – Funktion 23 mit 0 meldet im Kern
	 * immer „kein Ereignis“; während langer Arbeit (Box-Aufbau in vielen
	 * Schritten) kämen sonst keine Eingaben an */
#ifdef ESP_PLATFORM
	int64_t warten_ab = esp_timer_get_time();
#endif
	if (timeout == 0)
		ev = _ksys_check_event();
	else if (timeout < 0)
		ev = _ksys_wait_event_timeout(100);
	else
		ev = _ksys_wait_event_timeout((uint32_t)((timeout + 9) / 10));
#ifdef ESP_PLATFORM
	int64_t gewartet = esp_timer_get_time() - warten_ab;
#endif
	switch (ev) {
	case KSYS_EVENT_REDRAW:
		/* das Bild des Fensters kann ein neues sein, Stil und Farben
		 * auch: alles neu zeichnen */
		fenster_zeichnen();
		ns_alles_neu();
		ns_design_pruefen(ns_tab_aktiv());
		break;
	case KSYS_EVENT_KEY: {
		ksys_oskey_t k = _ksys_get_key();
		int c;
		if (k.state == 1)
			break;
		/* Zustand 3: Unicode in den oberen 16 Bit (Zeichen ohne cp866) */
		c = k.state == 3 ? 0x10000 + (int)(k.val >> 16) : taste_nsfb(k.code);
		if (c >= 0) {
			einreihen(NSFB_EVENT_KEY_DOWN, c);
			einreihen(NSFB_EVENT_KEY_UP, c);
		}
		break;
	}
	case KSYS_EVENT_BUTTON:
		knopf_holen();
		break;
	default:
		break;
	}
	/* Kam die Bildschirmtastatur noch während des Tipps, erfährt nur sie vom
	 * Loslassen: selbst nachsehen */
	if (ev == KSYS_EVENT_MOUSE || (knoepfe & ~_ksys_get_mouse_buttons()) != 0) {
		/* zuerst, wo die Seite steht: Ein Tipp gilt dort */
		ns_rolle_arbeit();
		maus();
	}
#ifdef ESP_PLATFORM
	takt(gewartet);
#endif
	if (zu) {
		event->type = NSFB_EVENT_CONTROL;
		event->value.controlcode = NSFB_CONTROL_QUIT;
		return true;
	}
	return holen(event);
}


/* libnsfb/src/surface/ram.c */
extern const nsfb_surface_rtns_t ram_rtns;

static const nsfb_surface_rtns_t esp32os_rtns = {
	.defaults = e_defaults,
	.initialise = e_initialise,
	.finalise = e_finalise,
	.input = e_input,
	.geometry = e_geometry,
};

/* Einstieg des Programms „browser“ (vom Rust-Programm nach dem
 * Zurückspielen der statischen Daten gerufen). */
void ns_transport_neue_sitzung(void); /* transport.h */

int ns_esp32os_main(const char *url)
{
	/* -b 16: das Frontend wählt Formate und Plotter passend zur Fläche;
	 * -w/-h: Arbeitsbereich des Fensters */
	static char breite[12], hoehe[12];
	static char *argv[] = { "netsurf", "--enable_javascript=1", "-f", "esp32os", "-b", "16", "-w", breite, "-h", hoehe, NULL, NULL };
	int b, h;
	/* Entwicklung (BR1): ohne JavaScript, wenn NS_JS_AUS gesetzt */
	if (getenv("NS_JS_AUS") != NULL)
		argv[1] = "--enable_javascript=0";
	/* Abrufe eines früheren (z. B. zwangsbeendeten) Browsers verwerfen */
	ns_transport_neue_sitzung();
	_nsfb_register_surface(NSFB_SURFACE_ABLE, &esp32os_rtns, "esp32os");
	/* Bitmaps (Bilder, Baumansicht der Lesezeichen) legt das Frontend auf
	 * libnsfbs RAM-Fläche an. ram.c meldet sie über einen Konstruktor an –
	 * am Board ist diese Anmeldung beim Programmstart nicht mehr da (die
	 * statischen Daten liegen im PSRAM und werden erst danach gesetzt);
	 * ohne sie scheitert jedes guit->bitmap->create (B4, gemessen). */
	if (nsfb_type_from_name("ram") == NSFB_SURFACE_NONE)
		_nsfb_register_surface(NSFB_SURFACE_RAM, &ram_rtns, "ram");
	fenster_anlegen(&b, &h);
	snprintf(breite, sizeof breite, "%d", b);
	snprintf(hoehe, sizeof hoehe, "%d", h);
	/* ohne Adresse: Startseite mit Suchfeld (c/lesezeichen.c) */
	argv[10] = (char *)(url != NULL && url[0] != '\0' ? url : "about:welcome");
	{
		int r = netsurf_fb_main(11, argv);
		/* Z24: noch laufende Abrufe gehören jetzt niemandem mehr (NetSurf
		 * fragt nach fetcher_quit nicht mehr ab): gleich verwerfen statt
		 * bis zum nächsten Browserstart Verbindungen und PSRAM zu halten */
		ns_transport_neue_sitzung();
		return r;
	}
}
