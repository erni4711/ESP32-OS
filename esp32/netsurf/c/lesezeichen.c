/* ESP32-OS, Browser B4 (Auftrag 13.9): Lesezeichen, Verlauf und die Daten
 * des Browsers im Datenordner.
 *
 * - Datenordner: am Board /daten/netsurf (FAT im internen Flash über das
 *   ESP-IDF-Dateisystem, mit der Flash-Sperre), am PC (Tests) die
 *   Umgebungsvariable NS_DATEN_ORDNER; ohne Ordner bleibt alles im Speicher.
 * - Lesezeichen: NetSurfs Hotlist (Datei „Lesezeichen“, NetSurfs eigenes
 *   HTML-Format; beim ersten Start eine leere Liste statt NetSurfs
 *   Beispiel-Einträgen). Knopf „Merken“ in der Werkzeugleiste fügt die
 *   angezeigte Seite hinzu, „Gemerkt“ nimmt sie wieder heraus.
 * - Verlauf: NetSurf zeichnet jeden Besuch in seiner Adress-Datenbank auf
 *   (Datei „Adressen“: beim Start geladen, beim Öffnen der Liste und beim
 *   Beenden gespeichert). Cookies in der Datei „Cookies“.
 * - Knopf „Liste“: schreibt eine Seite mit grossen, antippbaren Einträgen
 *   – Lesezeichen und Verlauf (neueste zuerst, höchstens 100) – und
 *   öffnet sie.
 */
#include <errno.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <stdint.h>
#ifdef _WIN32
#include <direct.h>
#endif

#include "utils/errors.h"
#include "utils/log.h"
#include "utils/nsoption.h"
#include "utils/nsurl.h"
#include "netsurf/browser_window.h"

#include "aussehen.h"
#include "netsurf/content.h"
#include "netsurf/url_db.h"
#include "netsurf/cookie_db.h"
#include "content/hlcache.h"
#include "desktop/browser_private.h"
#include "desktop/hotlist.h"

#ifdef ESP_PLATFORM
#include "esp_log.h"
#define MELDEN(...) ESP_LOGI("ns_lesezeichen", __VA_ARGS__)
#else
#define MELDEN(...) NSLOG(netsurf, INFO, __VA_ARGS__)
#endif

#define MAX_VERLAUF 100
#define MAX_SAMMELN 400

static char ordner[200];
static bool bereit;

/* gui.c-Kopie: Beschriftung des Knopfs „Merken“ */
void ns_merken_knopf_neu(void);

static bool deutsch(void)
{
	const char *s = getenv("LANGUAGE");
	return s != NULL && strncmp(s, "de", 2) == 0;
}

/* Pfad einer Datei im Datenordner; false ohne Ordner */
static bool pfad(char *buf, size_t n, const char *name)
{
	if (ordner[0] == '\0')
		return false;
	snprintf(buf, n, "%s/%s", ordner, name);
	return true;
}

static void ordner_anlegen(const char *p)
{
#ifdef _WIN32
	if (_mkdir(p) != 0 && errno != EEXIST)
#else
	if (mkdir(p, 0755) != 0 && errno != EEXIST)
#endif
		NSLOG(netsurf, WARNING, "Datenordner %s nicht angelegt", p);
}

/* B7 (localStorage, c/js_quickjs.c): Ordner für die Ablage je Herkunft,
 * angelegt; NULL ohne Datenordner. */
const char *ns_speicher_ordner(void)
{
	static char sp[220];
	if (ordner[0] == '\0')
		return NULL;
	snprintf(sp, sizeof sp, "%s/speicher", ordner);
	ordner_anlegen(sp);
	return sp;
}

/* B8 (c/download.c): Ordner für Downloads, angelegt; NULL ohne Datenordner.
 * Am Board neben dem Datenordner (/daten/Downloads), in Tests darin. */
const char *ns_download_ordner(void)
{
	static char dl[220];
	if (ordner[0] == '\0')
		return NULL;
	if (strcmp(ordner, "/daten/netsurf") == 0)
		snprintf(dl, sizeof dl, "/daten/Downloads");
	else
		snprintf(dl, sizeof dl, "%s/Downloads", ordner);
	ordner_anlegen(dl);
	return dl;
}

/* Z24: Datei atomar ersetzen. Erst „<ziel>.neu“ ganz schreiben, dann die
 * alte Datei weg und umbenennen (FAT ersetzt beim Umbenennen nicht). Strom
 * weg beim Schreiben: die alte Datei bleibt; zwischen Löschen und
 * Umbenennen: beim Start gilt „.neu“ (wiederherstellen). */
static void neu_pfad(char *neu, size_t n, const char *ziel)
{
	snprintf(neu, n, "%s.neu", ziel);
}

/* Freier Platz auf dem Datenträger von `pfad` in Bytes (UINT64_MAX =
 * unbekannt); Tests setzen NS_TEST_PLATZ_FREI */
#ifdef ESP_PLATFORM
int esp32os_fat_info(const char *ort, uint64_t *gesamt, uint64_t *frei); /* firmware, sdkarte.c */
#endif
static uint64_t platz_frei(const char *pfad)
{
	const char *e = getenv("NS_TEST_PLATZ_FREI");
	if (e != NULL && e[0] != '\0')
		return strtoull(e, NULL, 10);
#ifdef ESP_PLATFORM
	{
		/* Einhängepunkt: erster Pfadteil („/daten“, „/sd“) */
		char ort[32];
		const char *sl = pfad[0] == '/' ? strchr(pfad + 1, '/') : NULL;
		uint64_t gesamt = 0, frei = 0;
		size_t l = sl != NULL ? (size_t)(sl - pfad) : strlen(pfad);
		if (l == 0 || l >= sizeof ort)
			return UINT64_MAX;
		memcpy(ort, pfad, l);
		ort[l] = '\0';
		return esp32os_fat_info(ort, &gesamt, &frei) == 0 ? frei : UINT64_MAX;
	}
#else
	/* PC (Tests): unbekannt, nur NS_TEST_PLATZ_FREI */
	(void)pfad;
	return UINT64_MAX;
#endif
}

/* Review Z24: NetSurf prüft beim Schreiben keine Fehler – bei vollem
 * Speicher wäre die .neu-Datei abgeschnitten, aber nicht leer. Ganz gilt
 * sie nur, wenn sie mit einem Zeilenende schliesst und danach noch
 * PLATZ_RESERVE frei ist. */
#define PLATZ_RESERVE (16u * 1024u)
static bool ganz_geschrieben(const char *neu)
{
	FILE *f;
	int c = EOF;
	if (platz_frei(neu) < PLATZ_RESERVE)
		return false;
	f = fopen(neu, "rb");
	if (f == NULL)
		return false;
	if (fseek(f, -1, SEEK_END) == 0)
		c = fgetc(f);
	fclose(f);
	return c == '\n';
}

static void ersetzen(const char *ziel)
{
	char neu[280];
	struct stat st;
	neu_pfad(neu, sizeof neu, ziel);
	if (stat(neu, &st) != 0 || st.st_size == 0 || !ganz_geschrieben(neu)) {
		MELDEN("%s nicht ersetzt (Speicher voll oder unvollständig)", ziel);
		remove(neu);
		return;
	}
	remove(ziel);
	if (rename(neu, ziel) != 0)
		MELDEN("%s nicht ersetzt (errno %d)", ziel, errno);
}

static void wiederherstellen(const char *ziel)
{
	char neu[280];
	struct stat st;
	neu_pfad(neu, sizeof neu, ziel);
	if (stat(neu, &st) != 0)
		return;
	if (stat(ziel, &st) != 0) {
		/* zwischen Löschen und Umbenennen unterbrochen: „.neu“ ist ganz */
		if (rename(neu, ziel) == 0)
			MELDEN("%s aus .neu wiederhergestellt", ziel);
	} else {
		/* beim Schreiben unterbrochen: halbe Datei weg */
		remove(neu);
	}
}

/* Test (Z24): Beenden ohne Speichern wie nach einem Absturz */
static bool test_ohne_speichern(void)
{
	const char *e = getenv("NS_TEST_ENDE_OHNE_SPEICHERN");
	return e != NULL && e[0] != '\0';
}

/* Vor netsurf_init (gui.c-Kopie): Datenordner bestimmen, Cookie-Dateien */
void ns_daten_optionen(void)
{
	const char *e = getenv("NS_DATEN_ORDNER");
	char p[256];
	if (e != NULL && e[0] != '\0')
		snprintf(ordner, sizeof ordner, "%s", e);
#ifdef ESP_PLATFORM
	else
		snprintf(ordner, sizeof ordner, "/daten/netsurf");
#endif
	if (ordner[0] == '\0')
		return;
	ordner_anlegen(ordner);
	if (pfad(p, sizeof p, "Cookies")) {
		wiederherstellen(p);
		nsoption_set_charp(cookie_file, strdup(p));
		nsoption_set_charp(cookie_jar, strdup(p));
	}
}

/* Nach netsurf_init: Adress-Datenbank laden, Lesezeichen anlegen */
void ns_daten_start(void)
{
	char p[256];
	struct stat st;
	nserror e;
	if (pfad(p, sizeof p, "Adressen"))
		wiederherstellen(p);
	if (pfad(p, sizeof p, "Adressen") && stat(p, &st) == 0)
		urldb_load(p);
	if (pfad(p, sizeof p, "Lesezeichen")) {
		if (stat(p, &st) != 0) {
			/* erste Benutzung: leere Liste (sonst legt NetSurf seine
			 * Beispiel-Lesezeichen an) */
			FILE *f = fopen(p, "w");
			if (f != NULL) {
				fputs("<html><head><title>Lesezeichen</title></head><body>\n<ul>\n</ul>\n</body></html>\n", f);
				fclose(f);
			}
		}
		e = hotlist_init(p, p);
	} else {
		e = hotlist_init(NULL, NULL);
	}
	bereit = e == NSERROR_OK;
	MELDEN("Datenordner %s, Lesezeichen %s (%d)", ordner[0] ? ordner : "(keiner)", bereit ? "bereit" : "FEHLER", (int)e);
}

static void adressen_speichern(void)
{
	char p[256], neu[280];
	if (!pfad(p, sizeof p, "Adressen"))
		return;
	neu_pfad(neu, sizeof neu, p);
	if (urldb_save(neu) == NSERROR_OK)
		ersetzen(p);
	else
		remove(neu);
}

/* Beim Beenden (gui.c-Kopie, statt urldb_save_cookies) und zwischendurch:
 * Cookies atomar in den Datenordner; ohne Ordner wie bisher nach
 * cookie_jar */
static void cookies_speichern(void)
{
	char p[256], neu[280];
	if (!pfad(p, sizeof p, "Cookies")) {
		if (nsoption_charp(cookie_jar) != NULL)
			urldb_save_cookies(nsoption_charp(cookie_jar));
		return;
	}
	neu_pfad(neu, sizeof neu, p);
	urldb_save_cookies(neu);
	ersetzen(p);
}

void ns_cookies_speichern(void)
{
	if (!test_ohne_speichern())
		cookies_speichern();
}

/* Z24: Nach dem Ende eines Ladens (c/meldung.c), höchstens alle
 * SPEICHERN_ALLE_S Sekunden: Verlauf und Cookies sichern – vorher nur beim
 * sauberen Beenden; nach „Speicher voll“, Zwangsbeenden oder Stromausfall
 * war die Sitzung weg. */
#ifndef SPEICHERN_ALLE_S
#define SPEICHERN_ALLE_S 60
#endif
void ns_daten_zwischenspeichern(void)
{
	static time_t zuletzt;
	time_t jetzt = time(NULL);
	if (ordner[0] == '\0')
		return;
	if (zuletzt != 0 && jetzt >= zuletzt && jetzt - zuletzt < SPEICHERN_ALLE_S)
		return;
	zuletzt = jetzt;
	adressen_speichern();
	cookies_speichern();
}

/* Beim Beenden (gui_quit der gui.c-Kopie) */
void ns_daten_ende(void)
{
	if (!test_ohne_speichern())
		adressen_speichern();
	if (bereit) {
		hotlist_fini();
		bereit = false;
	}
}

/* Adresse der angezeigten bzw. ladenden Seite */
static nsurl *seite(struct browser_window *bw)
{
	struct hlcache_handle *h = bw->current_content != NULL ? bw->current_content : bw->loading_content;
	return h != NULL ? hlcache_handle_get_url(h) : NULL;
}

/* Nur echte Seiten kommen in Lesezeichen und Liste */
static bool merkbar(nsurl *u)
{
	const char *a = nsurl_access(u);
	return strncmp(a, "http://", 7) == 0 || strncmp(a, "https://", 8) == 0;
}

/* Ist die gezeigte Seite gemerkt? (Stern in der Werkzeugleiste) */
bool ns_gemerkt(struct browser_window *bw)
{
	nsurl *u = bw != NULL ? seite(bw) : NULL;
	return bereit && u != NULL && merkbar(u) && hotlist_has_url(u);
}

/* Knopf „Merken“: Seite in die Lesezeichen bzw. wieder heraus */
void ns_lesezeichen_umschalten(struct browser_window *bw)
{
	nsurl *u;
	if (!bereit || bw == NULL || (u = seite(bw)) == NULL || !merkbar(u)) {
		MELDEN("Merken: nicht möglich (bereit %d)", bereit);
		return;
	}
	if (hotlist_has_url(u)) {
		hotlist_remove_url(u);
		MELDEN("Lesezeichen entfernt: %s", nsurl_access(u));
	} else {
		nserror e = hotlist_add_url(u);
		MELDEN("Lesezeichen gemerkt: %s (%d)", nsurl_access(u), (int)e);
	}
	ns_merken_knopf_neu();
}

/* --------------------------------------------------- Seite „Liste“ */

static void html_text(FILE *f, const char *s)
{
	for (; s != NULL && *s; s++) {
		switch (*s) {
		case '<': fputs("&lt;", f); break;
		case '>': fputs("&gt;", f); break;
		case '&': fputs("&amp;", f); break;
		case '"': fputs("&quot;", f); break;
		default: fputc(*s, f); break;
		}
	}
}

static void eintrag(FILE *f, nsurl *u, const char *titel, const char *zusatz)
{
	lwc_string *host = nsurl_get_component(u, NSURL_HOST);
	fputs("<a class=\"e\" href=\"", f);
	html_text(f, nsurl_access(u));
	fputs("\">", f);
	html_text(f, titel != NULL && titel[0] != '\0' ? titel : nsurl_access(u));
	fputs("<span class=\"u\">", f);
	if (host != NULL) {
		html_text(f, lwc_string_data(host));
		lwc_string_unref(host);
	}
	if (zusatz != NULL) {
		fputs(" · ", f);
		html_text(f, zusatz);
	}
	fputs("</span></a>\n", f);
}

struct liste_ctx {
	FILE *f;
	unsigned n;
};

static nserror lz_ordner_rein(void *ctx, const char *title)
{
	(void)ctx;
	(void)title;
	return NSERROR_OK;
}

static nserror lz_adresse(void *ctx, struct nsurl *url, const char *title)
{
	struct liste_ctx *l = ctx;
	eintrag(l->f, url, title, NULL);
	l->n++;
	return NSERROR_OK;
}

static nserror lz_ordner_raus(void *ctx)
{
	(void)ctx;
	return NSERROR_OK;
}

struct besuch {
	nsurl *url;
	char *titel;
	time_t zuletzt;
};

static struct besuch *besuche;
static unsigned n_besuche;

static bool besuch_sammeln(struct nsurl *url, const struct url_data *d)
{
	if (d->visits == 0 || !merkbar(url))
		return true;
	if (n_besuche < MAX_SAMMELN) {
		besuche[n_besuche].url = nsurl_ref(url);
		besuche[n_besuche].titel = d->title != NULL ? strdup(d->title) : NULL;
		besuche[n_besuche].zuletzt = d->last_visit;
		n_besuche++;
		return true;
	}
	/* voll (B8-Review): die urldb läuft nach Hosts, nicht nach Zeit – ein
	 * neuerer Besuch ersetzt den ältesten gesammelten */
	{
		unsigned alt = 0;
		for (unsigned i = 1; i < n_besuche; i++)
			if (besuche[i].zuletzt < besuche[alt].zuletzt)
				alt = i;
		if (d->last_visit > besuche[alt].zuletzt) {
			nsurl_unref(besuche[alt].url);
			free(besuche[alt].titel);
			besuche[alt].url = nsurl_ref(url);
			besuche[alt].titel = d->title != NULL ? strdup(d->title) : NULL;
			besuche[alt].zuletzt = d->last_visit;
		}
	}
	return true;
}

static int neueste_zuerst(const void *a, const void *b)
{
	const struct besuch *x = a, *y = b;
	return x->zuletzt < y->zuletzt ? 1 : x->zuletzt > y->zuletzt ? -1 : 0;
}

/* Liste schreiben; Pfad der Datei in `datei` */
static bool liste_schreiben(char *datei, size_t n)
{
	bool de = deutsch();
	struct liste_ctx l;
	unsigned i;
	FILE *f;
	if (!pfad(datei, n, "liste.html"))
		return false;
	f = fopen(datei, "w");
	if (f == NULL)
		return false;
	fputs("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>", f);
	fputs(de ? "Lesezeichen und Verlauf" : "Bookmarks and history", f);
	/* Farben der Oberfläche (hell oder dunkel) */
	fputs("</title><style>\n", f);
	fputs(ns_dunkel() ? "body { background: #121a2a; color: #f4f6fa; }\n"
			    "a.e { background: #1c2638; border-color: #2d394f; color: #8fb9ff; }\n"
			    "span.u, p.leer { color: #b4bccb; }\n"
			  : "body { background: #f3f6fb; color: #101624; }\n"
			    "a.e { background: white; border-color: #dbe1eb; color: #1364e0; }\n"
			    "span.u, p.leer { color: #4c5464; }\n",
	      f);
	fputs("body { margin: 0; padding: 0 14px 14px 14px; font-family: sans-serif; }\n"
	      "h1 { margin: 14px 0 0 0; font-size: 1.5em; }\n"
	      "h2 { margin: 16px 0 6px 0; font-size: 1.1em; }\n"
	      "a.e { display: block; margin: 6px 0; padding: 9px 14px; border-width: 1px; border-style: solid; border-radius: 12px; "
	      "text-decoration: none; font-weight: bold; }\n"
	      "span.u { display: block; font-size: 0.85em; font-weight: normal; }\n"
	      "p.leer { margin: 6px 0; }\n"
	      "</style></head><body>\n<h1>",
	      f);
	fputs(de ? "Lesezeichen und Verlauf" : "Bookmarks and history", f);
	fputs("</h1>\n<h2>", f);
	fputs(de ? "Lesezeichen" : "Bookmarks", f);
	fputs("</h2>\n", f);
	l.f = f;
	l.n = 0;
	if (bereit)
		hotlist_iterate(&l, lz_ordner_rein, lz_adresse, lz_ordner_raus);
	if (l.n == 0) {
		fputs("<p class=\"leer\">", f);
		fputs(de ? "Noch keine. Der Stern in der Werkzeugleiste merkt die angezeigte Seite."
			 : "None yet. The star in the toolbar saves the page you are viewing.", f);
		fputs("</p>\n", f);
	}
	fputs("<h2>", f);
	fputs(de ? "Verlauf" : "History", f);
	fputs("</h2>\n", f);
	besuche = calloc(MAX_SAMMELN, sizeof *besuche);
	n_besuche = 0;
	if (besuche != NULL) {
		urldb_iterate_entries(besuch_sammeln);
		qsort(besuche, n_besuche, sizeof *besuche, neueste_zuerst);
		for (i = 0; i < n_besuche; i++) {
			if (i < MAX_VERLAUF) {
				char wann[32];
				struct tm *t = localtime(&besuche[i].zuletzt);
				if (t != NULL)
					strftime(wann, sizeof wann, "%d.%m.%Y %H:%M", t);
				else
					wann[0] = '\0';
				eintrag(f, besuche[i].url, besuche[i].titel, wann);
			}
			nsurl_unref(besuche[i].url);
			free(besuche[i].titel);
		}
		free(besuche);
		besuche = NULL;
	}
	MELDEN("Liste geschrieben: %u Lesezeichen, %u besuchte Seiten", l.n, n_besuche);
	if (n_besuche == 0) {
		fputs("<p class=\"leer\">", f);
		fputs(de ? "Noch keine besuchten Seiten." : "No pages visited yet.", f);
		fputs("</p>\n", f);
	}
	fputs("</body></html>\n", f);
	fclose(f);
	return true;
}

/* Knopf „Liste“: Liste schreiben und öffnen */
void ns_liste_oeffnen(struct browser_window *bw)
{
	char datei[256], adresse[300];
	nsurl *u;
	if (bw == NULL)
		return;
	adressen_speichern();
	if (!liste_schreiben(datei, sizeof datei)) {
		NSLOG(netsurf, WARNING, "Liste nicht geschrieben (kein Datenordner)");
		return;
	}
	/* file:///… (Windows-Pfade mit Laufwerk: file:///C:/…) */
	snprintf(adresse, sizeof adresse, "file://%s%s", datei[0] == '/' ? "" : "/", datei);
	for (char *c = adresse; *c; c++)
		if (*c == '\\')
			*c = '/';
	if (nsurl_create(adresse, &u) == NSERROR_OK) {
		browser_window_navigate(bw, u, NULL, BW_NAVIGATE_HISTORY, NULL, NULL, NULL);
		nsurl_unref(u);
	}
}

/* Für die Tests */
bool ns_lesezeichen_hat(const char *adresse)
{
	nsurl *u;
	bool r;
	if (!bereit || nsurl_create(adresse, &u) != NSERROR_OK)
		return false;
	r = hotlist_has_url(u);
	nsurl_unref(u);
	return r;
}


/* Beenden messen (Extremtest 7.12.: Schliessen beim Laden dauerte
 * Sekunden): `was` NULL = Schliessen-Knopf gedrückt (Zeit merken), sonst ein
 * Schritt des Beendens mit der Zeit seit dem Knopf (Board-Log „ns_ende“) */
#ifdef ESP_PLATFORM
#include "esp_log.h"
#include "esp_timer.h"
#endif
void ns_ende_schritt(const char *was);
void ns_ende_schritt(const char *was)
{
#ifdef ESP_PLATFORM
	static int64_t seit;
	int64_t jetzt = esp_timer_get_time();
	if (was == NULL) {
		seit = jetzt;
		ESP_LOGI("ns_ende", "Schliessen gedrückt");
	} else {
		ESP_LOGI("ns_ende", "%s nach %lld ms", was, (long long)((jetzt - seit) / 1000));
	}
#else
	(void)was;
#endif
}
