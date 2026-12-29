/* ESP32-OS, Browser (Auftrag 13.9; Nutzer 22.11.): Rückfallebene ohne
 * JavaScript.
 *
 * Manche Seiten (Wikipedia mit den MediaWiki-Skripten) werden am Board mit
 * JavaScript nicht oder sehr spät angezeigt, oder ein Skript sprengt die
 * JS-Speichergrenze. Dann lädt der Browser die Seite ohne JavaScript neu:
 *
 * - Liste der Adressen, die in dieser Sitzung ohne JS laden (ohne
 *   Fragment verglichen). Die HTML-Kopie html.c fragt beim Anlegen einer
 *   Seite ns_ohne_js(): dann `enable_scripting = false` – nur für diese
 *   Seite, die nächste Seite läuft wieder mit JS.
 * - Zeitgrenze: Wird eine HTML-Seite nach NS_RUECKFALL_MS (12 s; am PC für
 *   Tests per Umgebungsvariable NS_RUECKFALL_MS) noch nicht angezeigt
 *   (Browserfenster hat noch einen ladenden Inhalt), wird JavaScript für
 *   diese Seite sofort abgeschaltet (ausstehende Skripte laufen nicht mehr)
 *   und die Seite ohne JavaScript neu geladen.
 * - JS-Speichergrenze: js_quickjs.c meldet „out of memory“ → ebenso.
 *   In beiden Fällen kommt die Adresse auf die Liste (Neuladen, Zurück).
 *   B10: Vorher blieb die halb aufgebaute Seite stehen – viele Seiten
 *   verstecken ihren Inhalt, bis ihre Skripte laufen, und blieben leer
 *   (20-Seiten-Test B9: SRF, Spiegel, YouTube, Wikipedia-Hauptseite …).
 *   Das Neuladen passte am Board am 22.11. nicht in den Heap (alte Seite mit
 *   4 MB JS-Laufzeit + neue); seit B10 hat jedes Dokument seine eigene
 *   Laufzeit mit 2 MB Grenze.
 * - Sprengt eine Seite den Speicher, merkt sich der Browser ihren Rechner
 *   dauerhaft (Datei „OhneJS“ im Datenordner): Alles von dort lädt gleich
 *   ohne JavaScript. Am Guition stand „Schweiz“ in der Wikipedia erst nach
 *   23 s da, weil jeder Artikel zweimal lud (25.12.).
 * - Knopf in der Werkzeugleiste (gui.c-Kopie, build.rs): „Ohne JS“ lädt
 *   die angezeigte Seite ohne JavaScript neu (dann auch mit <noscript>),
 *   „Mit JS“ wieder mit.
 *
 * Neu geladen wird aus der Ereignisschleife (ns_ohne_js_takt), nie aus
 * JavaScript oder einem Rückruf des Ladens heraus.
 */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "utils/errors.h"
#include "utils/log.h"
#include "utils/nsoption.h"
#include "utils/nsurl.h"
#include "utils/corestrings.h"
#include <nsutils/time.h>
#include "netsurf/browser_window.h"
#include "netsurf/content.h"
#include "netsurf/misc.h"
#include "netsurf/window.h"
#include "content/content.h"
#include "content/hlcache.h"
#include "desktop/browser_private.h"
#include "desktop/gui_internal.h"
#include "html/private.h"
#include "javascript/js.h"
#include "meldung.h"
#include "transport.h"

#ifdef ESP_PLATFORM
#include "esp_log.h"
#define MELDEN(...) ESP_LOGW("ns_ohne_js", __VA_ARGS__)
#else
#define MELDEN(...) NSLOG(netsurf, WARNING, __VA_ARGS__)
#endif

#define MAX_SEITEN 32
#define RUECKFALL_MS 8000
/* Zwischen Anhalten und Neuladen: abgebrochene Abrufe laufen aus, NetSurf
 * gibt die alte Seite (DOM, Skripte) frei, bevor die neue Speicher braucht.
 * Läuft kein Abruf mehr, geht es nach MINDESTENS_MS weiter. */
#define NEULADEN_NACH_MS 2000
#define MINDESTENS_MS 400
unsigned ns_abruf_aktiv(void); /* c/abruf.c */
bool ns_abruf_ganz(nsurl *u);
void ns_llcache_halten(const struct llcache_handle *h); /* llcache.c-Kopie */

static const nsurl_component OHNE_FRAGMENT = NSURL_SCHEME | NSURL_CREDENTIALS | NSURL_HOST | NSURL_PORT | NSURL_PATH |
					     NSURL_QUERY;

static nsurl *seiten[MAX_SEITEN];
static unsigned n_seiten, aelteste;
static unsigned rueckfaelle;

/* geplantes Neuladen (eines zur Zeit) und geplante Prüfung. Anhalten und
 * Neuladen treibt ns_ohne_js_takt aus der Ereignisschleife – nicht der
 * Scheduler von NetSurf: dessen Eintrag braucht malloc, und gerade nach
 * einem Speicherfehler schlug das fehl (Board Guition 13.12.: Seite blieb
 * bei „Laden 738 KB“ stehen, das Neuladen kam nie) */
static struct browser_window *lade_bw;
static nsurl *lade_url;
static enum { LADE_NICHTS, LADE_ANHALTEN, LADE_WARTEN } lade_phase;
static uint64_t lade_ab_ms;
static bool eben_geladen; /* in diesem Durchlauf neu geladen */
static struct browser_window *pruef_bw;
static int pruef_ms;

static int finden(nsurl *u)
{
	unsigned i;
	for (i = 0; i < n_seiten; i++)
		if (nsurl_compare(seiten[i], u, OHNE_FRAGMENT))
			return (int)i;
	return -1;
}

/* Dauerhaft je Rechner: '-' = ohne JavaScript, '+' = mit (der Nutzer wollte
 * es so). Gilt auch für alles darunter (de.wikipedia.org unter
 * wikipedia.org); der längste Name zählt. */
#define MAX_RECHNER 48
#define RECHNER_DATEI "OhneJS"
static struct { char art, name[64]; } rechner[MAX_RECHNER];
static unsigned n_rechner;

/* wikipedia.org: Schon das Startskript jedes Artikels braucht mehr als die
 * 2 MB, die eine Seite für JavaScript hat. hackaday.com: Der Bildwechsler
 * misst seine Höhe, bevor es ein Layout gibt, und macht sich unsichtbar.
 * fooby.ch: Das Skript für alte Browser ersetzt die Seite durch einen Rat an
 * ihre Entwickler. */
static const char *const OHNE_JS_BEKANNT[] = { "wikipedia.org", "hackaday.com", "fooby.ch" };

FILE *ns_daten_lesen(const char *name);                    /* c/lesezeichen.c */
void ns_daten_schreiben(const char *name, const char *text);

/* Rechnername der Adresse; false: keiner, oder zu lang */
static bool name_von(nsurl *u, char *name, size_t n)
{
	lwc_string *h = nsurl_get_component(u, NSURL_HOST);
	bool da = h != NULL && lwc_string_length(h) > 0 && lwc_string_length(h) < n;
	if (da) {
		memcpy(name, lwc_string_data(h), lwc_string_length(h));
		name[lwc_string_length(h)] = '\0';
	}
	if (h != NULL)
		lwc_string_unref(h);
	return da;
}

/* Ist `name` der Rechner `r` oder einer darunter? */
static bool gehoert_zu(const char *name, const char *r)
{
	size_t n = strlen(name), m = strlen(r);
	return n >= m && strcmp(name + n - m, r) == 0 && (n == m || name[n - m - 1] == '.');
}

/* Skripte dieser Rechner lädt der Browser nicht: Sie zählen Besuche, wählen
 * Werbung aus oder fragen nach der Zustimmung dazu. Zu lesen gibt es dort
 * nichts, aber sie brauchten den JavaScript-Speicher, der dann der Seite
 * selbst fehlte (srf.ch lud deshalb zweimal). Ohne Antwort auf die Frage gilt
 * die Zustimmung als nicht gegeben. */
static const char *const FREMD[] = {
	"googletagmanager.com", "google-analytics.com", "googlesyndication.com", "doubleclick.net", "fundingchoicesmessages.google.com",
	"usercentrics.eu", "cookielaw.org", "onetrust.com", "cookiebot.com", "consentmanager.net", "privacy-mgmt.com", "privacy-center.org",
	"connect.facebook.net", "adsrvr.org", "amazon-adsystem.com", "criteo.net", "taboola.com", "outbrain.com", "hotjar.com", "clarity.ms",
	"adobedtm.com", "omtrdc.net", "demdex.net", "tiqcdn.com", "quantummetric.com", "scorecardresearch.com", "chartbeat.com",
	"newrelic.com", "nr-data.net", "matomo.cloud", "mouseflow.com", "trustarc.com", "bat.bing.com", "analytics.tiktok.com",
	"tinypass.com", "piano.io",
};

/* Dieselben Zählskripte vom Rechner der Seite selbst (apple.com: 463 KB) */
static bool zaehlt(const char *adresse)
{
	static const char *const PFAD[] = { "/ac-analytics", "/matomo.js", "/piwik.js", "/gtm.js", "/gtag/js" };
	const char *l = strstr(adresse, "/launch-"); /* Adobe: launch-d1193b509421.min.js */
	unsigned i;
	for (i = 0; i < sizeof PFAD / sizeof PFAD[0]; i++)
		if (strstr(adresse, PFAD[i]) != NULL)
			return true;
	return l != NULL && strspn(l + 8, "0123456789abcdef") >= 10 && strstr(l, ".js") != NULL;
}

bool ns_fremdskript(struct nsurl *url);

bool ns_fremdskript(struct nsurl *url)
{
	char name[sizeof rechner[0].name];
	unsigned i;
	if (!name_von(url, name, sizeof name))
		return false;
	for (i = 0; i < sizeof FREMD / sizeof FREMD[0] && !gehoert_zu(name, FREMD[i]); i++)
		;
	return i < sizeof FREMD / sizeof FREMD[0] || zaehlt(nsurl_access(url));
}

static bool rechner_ohne(nsurl *u)
{
	char name[sizeof rechner[0].name];
	size_t laenge = 0;
	unsigned i;
	bool ohne;
	if (!name_von(u, name, sizeof name))
		return false;
	ohne = false;
	for (i = 0; i < sizeof OHNE_JS_BEKANNT / sizeof OHNE_JS_BEKANNT[0]; i++)
		ohne = ohne || gehoert_zu(name, OHNE_JS_BEKANNT[i]);
	for (i = 0; i < n_rechner; i++)
		if (strlen(rechner[i].name) > laenge && gehoert_zu(name, rechner[i].name)) {
			laenge = strlen(rechner[i].name);
			ohne = rechner[i].art == '-';
		}
	return ohne;
}

static void rechner_schreiben(void)
{
	char text[MAX_RECHNER * (sizeof rechner[0] + 1) + 1];
	size_t ab = 0;
	unsigned i;
	text[0] = '\0';
	for (i = 0; i < n_rechner; i++)
		ab += (size_t)snprintf(text + ab, sizeof text - ab, "%c%s\n", rechner[i].art, rechner[i].name);
	ns_daten_schreiben(RECHNER_DATEI, text);
}

/* Den Rechner der Adresse merken; ein neuer Eintrag steht hinten, voll
 * fällt der älteste weg */
static void rechner_merken(nsurl *u, char art)
{
	char name[sizeof rechner[0].name];
	unsigned i;
	if (!name_von(u, name, sizeof name))
		return;
	for (i = 0; i < n_rechner && strcmp(rechner[i].name, name) != 0; i++)
		;
	if (i == n_rechner && n_rechner == MAX_RECHNER)
		i = 0;
	if (i < n_rechner)
		memmove(&rechner[i], &rechner[i + 1], (--n_rechner - i) * sizeof rechner[0]);
	rechner[n_rechner].art = art;
	strcpy(rechner[n_rechner++].name, name);
	rechner_schreiben();
}

/* Beim Start (c/lesezeichen.c, sobald der Datenordner feststeht) */
void ns_ohne_js_lesen(void)
{
	char zeile[sizeof rechner[0] + 2];
	FILE *f = ns_daten_lesen(RECHNER_DATEI);
	n_rechner = 0;
	if (f == NULL)
		return;
	while (n_rechner < MAX_RECHNER && fgets(zeile, sizeof zeile, f) != NULL) {
		size_t n = strcspn(zeile, "\r\n");
		/* (eine Zeile ohne Ende ist zu lang oder halb) */
		if (zeile[n] == '\0' || n < 2 || (zeile[0] != '-' && zeile[0] != '+'))
			continue;
		zeile[n] = '\0';
		rechner[n_rechner].art = zeile[0];
		strcpy(rechner[n_rechner++].name, zeile + 1);
	}
	fclose(f);
}

/* Der Nutzer löscht den Verlauf: Auch hier stehen besuchte Rechner */
void ns_ohne_js_vergessen(void)
{
	n_rechner = 0;
	rechner_schreiben();
}

bool ns_ohne_js(struct nsurl *url)
{
	return url != NULL && (finden(url) >= 0 || rechner_ohne(url));
}

static void aufnehmen(nsurl *u)
{
	if (finden(u) >= 0)
		return;
	if (n_seiten < MAX_SEITEN) {
		seiten[n_seiten++] = nsurl_ref(u);
	} else {
		/* voll: die älteste Adresse ersetzen */
		nsurl_unref(seiten[aelteste]);
		seiten[aelteste] = nsurl_ref(u);
		aelteste = (aelteste + 1) % MAX_SEITEN;
	}
}

static void entfernen(nsurl *u)
{
	int i = finden(u);
	if (i < 0)
		return;
	nsurl_unref(seiten[i]);
	seiten[i] = seiten[--n_seiten];
	seiten[n_seiten] = NULL;
	if (aelteste >= n_seiten)
		aelteste = 0;
}

static nsurl *seite(struct browser_window *bw);
static void neu_laden(struct browser_window *bw, nsurl *u);

void ns_seite_raeumen(struct browser_window *bw); /* c/tabs.c */

static void laden(void)
{
	struct browser_window *bw = lade_bw;
	nsurl *u = lade_url;
	lade_phase = LADE_NICHTS;
	lade_bw = NULL;
	lade_url = NULL;
	if (bw == NULL || u == NULL)
		return;
	eben_geladen = true;
	ns_seite_raeumen(bw);
	{
		/* Scheiterte der erste Versuch, ehe die Seite stand, fehlt sie noch
		 * im Verlauf, auch dem für „Zurück“ */
		const struct history_entry *da = bw->history != NULL ? bw->history->current : NULL;
		bool neu = da == NULL || !nsurl_compare(da->page.url, u, NSURL_COMPLETE);
		nserror r = browser_window_navigate(bw, u, NULL, neu ? BW_NAVIGATE_HISTORY : BW_NAVIGATE_NONE, NULL, NULL, NULL);
		MELDEN("neu laden (%d): %s", (int)r, nsurl_access(u));
		ns_llcache_halten(NULL);
	}
	nsurl_unref(u);
}

static uint64_t jetzt_ms(void)
{
	uint64_t ms = 0;
	nsu_getmonotonic_ms(&ms);
	return ms;
}

/* Ohne WLAN steht die Fehlerseite da (gleich nach dem Einschalten verbindet es
 * sich erst): Sobald es da ist, lädt die Seite von selbst, wenn das Fenster
 * noch die Fehlerseite zeigt. */
static struct browser_window *wlan_bw;
static nsurl *wlan_url;
static uint64_t wlan_ab_ms;

static void wlan_vergessen(void)
{
	if (wlan_url != NULL)
		nsurl_unref(wlan_url);
	wlan_url = NULL;
	wlan_bw = NULL;
}

/* desktop/browser_window.c-Kopie: `u` liess sich nicht laden */
void ns_wlan_abwarten(struct browser_window *bw, nsurl *u);
void ns_wlan_abwarten(struct browser_window *bw, nsurl *u)
{
	const char *a = nsurl_access(u);
	if (ns_transport_wlan() || bw == NULL || strncmp(a, "http", 4) != 0)
		return;
	/* Iframe: Sein Fenster geht mit der Seite, ohne dass
	 * ns_ohne_js_fenster_weg es erfährt. Formular: Die Adresse allein, ohne
	 * das Eingetippte, ist nicht das, was gemeint war. */
	if (bw->parent != NULL || bw->loading_parameters.post_urlenc != NULL || bw->loading_parameters.post_multipart != NULL)
		return;
	wlan_vergessen();
	wlan_bw = bw;
	wlan_url = nsurl_ref(u);
}

static void wlan_takt(void)
{
	nsurl *u;
	if (wlan_url == NULL || jetzt_ms() < wlan_ab_ms)
		return;
	wlan_ab_ms = jetzt_ms() + 300;
	if (!ns_transport_wlan() || wlan_bw->loading_content != NULL)
		return;
	u = seite(wlan_bw);
	if (u != NULL && nsurl_compare(u, corestring_nsurl_about_query_fetcherror, NSURL_COMPLETE)) {
		MELDEN("WLAN ist da: %s", nsurl_access(wlan_url));
		neu_laden(wlan_bw, wlan_url);
	}
	wlan_vergessen();
}

/* Wie lange die Ereignisschleife höchstens schlafen darf, damit
 * ns_ohne_js_takt rechtzeitig drankommt. (NetSurf schläft ohne Arbeit 10 s:
 * So lange stand am Waveshare die Fehlerseite, obwohl das WLAN da war.)
 * `timeout` stammt von vor dem Takt: Lädt die Seite seither, ist sofort
 * etwas zu tun. */
int ns_ohne_js_schlaf(int timeout)
{
	if (eben_geladen) {
		eben_geladen = false;
		return 0;
	}
	int h = lade_phase != LADE_NICHTS ? 50 : wlan_url != NULL ? 300 : timeout;
	return timeout < 0 || h < timeout ? h : timeout;
}

/* Durchläufe der Ereignisschleife; jeder zeichnet höchstens einmal
 * (image_cache.c-Kopie) */
unsigned ns_durchlauf = 1;

/* Aus der Ereignisschleife (flaeche_esp32os.c e_input, jeder Durchlauf) */
void ns_ohne_js_takt(void)
{
	ns_durchlauf += 1 + (ns_durchlauf + 1 == 0);
	wlan_takt();
	if (lade_phase == LADE_NICHTS)
		return;
	if (lade_bw == NULL || lade_url == NULL) {
		lade_phase = LADE_NICHTS;
		return;
	}
	if (lade_phase == LADE_ANHALTEN) {
		/* den alten Ladevorgang ganz anhalten: seine Abrufe (z. B.
		 * grosse Skriptpakete) und sein JavaScript geben Speicher frei,
		 * bevor die Seite neu geladen wird */
		lade_phase = LADE_WARTEN;
		lade_ab_ms = jetzt_ms() + NEULADEN_NACH_MS;
		browser_window_stop(lade_bw);
		return;
	}
	if (jetzt_ms() + (ns_abruf_aktiv() == 0 ? NEULADEN_NACH_MS - MINDESTENS_MS : 0) >= lade_ab_ms)
		laden();
}

static void neu_laden(struct browser_window *bw, nsurl *u)
{
	/* ohne JavaScript: Das HTML ist schon da (am Waveshare gespart: 3 s) */
	struct hlcache_handle *h = bw->loading_content != NULL ? bw->loading_content : bw->current_content;
	ns_llcache_halten(h != NULL && ns_ohne_js(u) && ns_abruf_ganz(u) && nsurl_compare(hlcache_handle_get_url(h), u, OHNE_FRAGMENT)
				  ? content_get_llcache_handle(hlcache_handle_get_content(h))
				  : NULL);
	if (lade_url != NULL)
		nsurl_unref(lade_url);
	lade_bw = bw;
	lade_url = nsurl_ref(u);
	lade_phase = LADE_ANHALTEN;
}

/* Interne Seiten (Fehlerseiten about:…, resource:) nie ohne JS neu laden */
static bool intern(nsurl *u)
{
	const char *a = nsurl_access(u);
	return strncmp(a, "about:", 6) == 0 || strncmp(a, "resource:", 9) == 0;
}

/* Adresse der Seite, die das Fenster gerade lädt bzw. zeigt */
static nsurl *seite(struct browser_window *bw)
{
	struct hlcache_handle *h = bw->loading_content != NULL ? bw->loading_content : bw->current_content;
	return h != NULL ? hlcache_handle_get_url(h) : NULL;
}

/* Die Adresse ab jetzt anders laden als bisher; true: ohne JavaScript */
static bool umstellen(nsurl *u)
{
	bool ohne = !ns_ohne_js(u);
	if (ohne) {
		aufnehmen(u);
	} else {
		entfernen(u);
		if (rechner_ohne(u))
			rechner_merken(u, '+');
	}
	return ohne;
}

/* Menü „Ohne JavaScript laden“ / „Mit JavaScript laden“ */
void ns_ohne_js_umschalten(struct browser_window *bw)
{
	nsurl *u;
	if (bw == NULL || (u = seite(bw)) == NULL)
		return;
	MELDEN("%s JavaScript neu laden (Knopf): %s", umstellen(u) ? "ohne" : "mit", nsurl_access(u));
	neu_laden(bw, u);
}

/* Lädt das Fenster seine Seite ohne JavaScript? (Eintrag im Menü) */
bool ns_ohne_js_an(struct browser_window *bw)
{
	nsurl *u = bw != NULL ? seite(bw) : NULL;
	return u != NULL && ns_ohne_js(u);
}

/* JavaScript dieser Seite an Ort und Stelle abschalten */
static void js_aus(html_content *htmlc)
{
	htmlc->enable_scripting = false;
	if (htmlc->jsthread != NULL)
		js_closethread(htmlc->jsthread);
}

/* Ist `u` die Antwort auf ein abgeschicktes Formular? Neu geladen käme ein
 * GET, und das Ergebnis (Suche, Anmeldung) wäre weg. Nach einer Weiterleitung
 * ist es eine gewöhnliche Seite. */
static bool aus_formular(struct browser_window *bw, nsurl *u)
{
	const struct browser_fetch_parameters *p = bw->loading_content != NULL ? &bw->loading_parameters : &bw->current_parameters;
	return (p->post_urlenc != NULL || p->post_multipart != NULL) && p->url != NULL &&
	       nsurl_compare(p->url, u, NSURL_HOST | NSURL_PATH | NSURL_QUERY);
}

static void pruefen(void *p)
{
	struct browser_window *bw = p;
	struct hlcache_handle *h;
	nsurl *u;
	if (bw != pruef_bw)
		return;
	if (!nsoption_bool(enable_javascript)) {
		pruef_bw = NULL;
		return;
	}
	h = bw->loading_content;
	/* schon angezeigt (kein ladender Inhalt mehr) */
	if (h == NULL) {
		pruef_bw = NULL;
		return;
	}
	/* die Seite selbst ist noch nicht da (Netz langsam – dann hilft das
	 * Abschalten von JavaScript nicht): weiter beobachten */
	if (content_get_type(h) != CONTENT_HTML) {
		guit->misc->schedule(pruef_ms, pruefen, bw);
		return;
	}
	pruef_bw = NULL;
	u = hlcache_handle_get_url(h);
	if (u == NULL || intern(u) || ns_ohne_js(u))
		return;
	rueckfaelle++;
	MELDEN("Seite nach %d ms nicht angezeigt – ohne JavaScript neu laden: %s", pruef_ms, nsurl_access(u));
	aufnehmen(u);
	js_aus((html_content *)hlcache_handle_get_content(h));
	if (aus_formular(bw, u))
		return;
	/* Q2.4: Hinweis nach dem Neuladen */
	ns_meldung_merken(NS_MELDUNG_OHNE_JS_LANGSAM);
	neu_laden(bw, u);
}

static void neuladen_vergessen(void)
{
	lade_phase = LADE_NICHTS;
	lade_bw = NULL;
	ns_llcache_halten(NULL);
	if (lade_url != NULL) {
		nsurl_unref(lade_url);
		lade_url = NULL;
	}
}

void ns_meldung_ohne_js_weg(void); /* c/meldung.c */

/* Beim Beginn jedes Ladens des obersten Fensters (gui.c, Throbber) */
void ns_ohne_js_ladestart(struct browser_window *bw)
{
	const char *e = getenv("NS_RUECKFALL_MS");
	int ms = e != NULL && e[0] != '\0' ? atoi(e) : RUECKFALL_MS;
	/* Während das Neuladen wartete, ging es anderswohin: Das gilt. (Nach dem
	 * Anhalten lädt nichts mehr; ein Iframe meldet sich auch hier.) */
	if (lade_phase == LADE_WARTEN && lade_bw == bw && bw->loading_content != NULL) {
		neuladen_vergessen();
		ns_meldung_ohne_js_weg();
	}
	if (pruef_bw != NULL)
		guit->misc->schedule(-1, pruefen, pruef_bw);
	pruef_bw = bw;
	pruef_ms = ms < 1 ? 1 : ms;
	guit->misc->schedule(pruef_ms, pruefen, bw);
}

/* Von js_quickjs.c: ein Skript hat die JS-Speichergrenze gesprengt. `bw`
 * ist das Fenster des JS-Threads (htmlc->bw ist während des Parsens noch
 * nicht gesetzt). */
void ns_ohne_js_anfordern(struct browser_window *bw, html_content *htmlc)
{
	nsurl *u;
	if (bw == NULL || htmlc == NULL)
		return;
	/* Z24: Unterfenster (Iframe): nicht das Iframe-Fenster neu laden – es
	 * wird mit der Seite abgeräumt, ohne dass ns_ohne_js_fenster_weg es
	 * erfährt (Neuladen dann auf freigegebenem Fenster). Sein Skript endet
	 * ohnehin mit Fehler; JavaScript des Iframes aus. */
	if (bw->parent != NULL) {
		/* wie js_aus, aber ohne den Knopf „Ohne JS“: die Seite selbst
		 * läuft weiter mit JavaScript (Review Z24) */
		htmlc->enable_scripting = false;
		if (htmlc->jsthread != NULL)
			js_closethread(htmlc->jsthread);
		return;
	}
	u = content_get_url(&htmlc->base);
	if (u == NULL || intern(u) || ns_ohne_js(u))
		return;
	rueckfaelle++;
	MELDEN("JS-Speichergrenze überschritten – ohne JavaScript neu laden: %s", nsurl_access(u));
	aufnehmen(u);
	rechner_merken(u, '-');
	/* läuft aus dem Skript heraus: js_closethread setzt nur Merker und
	 * hält Zeitgeber/Neu-Layout an, das Skript endet ohnehin mit Fehler;
	 * neu_laden plant nur (Anhalten und Laden kommen über den Planer) */
	js_aus(htmlc);
	if (aus_formular(bw, u))
		return;
	/* Q2.4: Hinweis „JavaScript-Speicher voll“ nach dem Neuladen */
	ns_meldung_merken(NS_MELDUNG_OHNE_JS_SPEICHER);
	neu_laden(bw, u);
}

/* K265: Neben den Skripten hat kein Bild Platz (tagesschau.de). Steht die Seite
 * noch am Anfang und schreibt niemand in ein Feld, lädt sie ohne JavaScript
 * neu; sonst bleibt es beim Rat in der Leiste. */
bool ns_ohne_js_fuer_bilder(struct browser_window *bw, html_content *c);
bool ns_ohne_js_fuer_bilder(struct browser_window *bw, html_content *c)
{
	int x = 0, y = 0;
	if (bw != c->bw || c->focus_type == HTML_FOCUS_TEXTAREA || !guit->window->get_scroll(bw->window, &x, &y) || y > 0)
		return false;
	ns_ohne_js_anfordern(bw, c);
	return true;
}

/* Y2 (Board 13.12., Wikipedia „RISC-V“, 1,09 MB HTML): eine Seite mit
 * JavaScript scheitert am Speicher – das JavaScript belegte den Heap, das
 * HTML wurde nach 520 KB abgeschnitten und dann schlug ein DOM-Aufruf fehl
 * (bei vollem Heap kommen NOMEM, DOM-, CSS- und Box-Fehler vor). Ohne
 * JavaScript bleibt der Heap für HTML und Layout. Aus der Kopie von
 * browser_window.c (Fehler eines Inhalts); nur im Hauptfenster und nur
 * für HTML. Stufe 1 (JavaScript an): ohne JavaScript neu laden, die
 * Adresse kommt auf die Liste. Stufe 2 (schon ohne JavaScript): mit
 * halbierter HTML-Grenze neu laden, so oft es nötig ist (bis 64 KB).
 * true: Neuladen ist geplant, keine Fehlerseite. */
bool ns_abruf_kuerzen(nsurl *u);      /* c/abruf.c */
size_t ns_abruf_grenze(nsurl *u);
bool ns_alte_seite_weg(nsurl *u);     /* c/tabs.c: Vielleicht reicht schon das */

bool ns_ohne_js_bei_fehler(struct browser_window *bw, struct hlcache_handle *c, nserror code)
{
	html_content *htmlc;
	nsurl *u;
	if (bw == NULL || c == NULL || bw->parent != NULL)
		return false;
	if (code != NSERROR_NOMEM && code != NSERROR_DOM && code != NSERROR_CSS && code != NSERROR_BOX_CONVERT)
		return false;
	if (content_get_type(c) != CONTENT_HTML)
		return false;
	u = hlcache_handle_get_url(c);
	if (u == NULL || intern(u) || aus_formular(bw, u))
		return false;
	htmlc = (html_content *)hlcache_handle_get_content(c);
	/* Stufe 2: auch ohne JavaScript zu gross – mit halbierter HTML-Grenze
	 * neu laden (c/abruf.c), bis die Seite passt; scheitert es noch unter
	 * NS_HTML_KUERZEN_MIN, kommt die Fehlerseite */
	if (htmlc == NULL || !htmlc->enable_scripting) {
		if (!ns_alte_seite_weg(u) && !ns_abruf_kuerzen(u))
			return false;
		MELDEN("Speicherfehler %d ohne JavaScript – gekürzt auf %u KB neu laden: %s", (int)code,
		       (unsigned)(ns_abruf_grenze(u) / 1024), nsurl_access(u));
		/* den Hinweis „Seite zu gross“ setzt c/abruf.c beim Kürzen */
		neu_laden(bw, u);
		return true;
	}
	if (!nsoption_bool(enable_javascript) || ns_ohne_js(u))
		return false;
	rueckfaelle++;
	MELDEN("Speicherfehler %d mit JavaScript – ohne JavaScript neu laden: %s", (int)code, nsurl_access(u));
	aufnehmen(u);
	rechner_merken(u, '-');
	/* Q2.4: Hinweis „JavaScript-Speicher voll“ nach dem Neuladen */
	ns_meldung_merken(NS_MELDUNG_OHNE_JS_SPEICHER);
	neu_laden(bw, u);
	return true;
}

/* gui.c-Kopie, gui_window_destroy (B8-Review): ein Tab wird geschlossen –
 * geplante Prüfung und geplantes Neuladen dürfen sein Fenster nicht mehr
 * anfassen */
void ns_ohne_js_fenster_weg(struct browser_window *bw)
{
	if (bw == NULL)
		return;
	if (wlan_bw == bw)
		wlan_vergessen();
	if (pruef_bw == bw) {
		guit->misc->schedule(-1, pruefen, bw);
		pruef_bw = NULL;
	}
	if (lade_bw == bw)
		neuladen_vergessen();
}

/* Für die Tests: Adresse auf die Liste setzen */
bool ns_ohne_js_test_setzen(const char *adresse)
{
	nsurl *u;
	if (nsurl_create(adresse, &u) != NSERROR_OK)
		return false;
	aufnehmen(u);
	nsurl_unref(u);
	return true;
}

/* Für die Tests: lädt die Adresse ohne JavaScript? Mit `um` zuerst
 * umgestellt wie mit dem Knopf. */
bool ns_fremdskript_text(const char *adresse);

bool ns_fremdskript_text(const char *adresse)
{
	nsurl *u;
	bool ja;
	if (nsurl_create(adresse, &u) != NSERROR_OK)
		return false;
	ja = ns_fremdskript(u);
	nsurl_unref(u);
	return ja;
}

bool ns_ohne_js_test_fragen(const char *adresse, bool um)
{
	nsurl *u;
	bool ohne;
	if (nsurl_create(adresse, &u) != NSERROR_OK)
		return false;
	if (um)
		umstellen(u);
	ohne = ns_ohne_js(u);
	nsurl_unref(u);
	return ohne;
}

/* Für die Tests: Anzahl automatischer Rückfälle */
unsigned ns_ohne_js_rueckfaelle(void)
{
	return rueckfaelle;
}
