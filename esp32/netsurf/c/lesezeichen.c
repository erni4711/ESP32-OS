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
 *   öffnet sie. Ihre Knöpfe zum Löschen sind Links auf „about:liste-…“,
 *   die ns_eigene_adresse vor dem Laden abfängt.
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
#include "utils/url.h"
#include "utils/utf8.h"
#include "netsurf/browser_window.h"

#include "aussehen.h"
#include "netsurf/content.h"
#include "netsurf/url_db.h"
#include "netsurf/cookie_db.h"
#include "content/hlcache.h"
#include "content/llcache.h"
#include "content/urldb.h"
#include "content/fetchers/about/private.h"
#include "desktop/browser_private.h"
#include "desktop/hotlist.h"

#include "meldung.h"

/* c/eingabe.c */
nserror ns_eingabe_zu_url(const char *text, struct nsurl **url);

#ifdef ESP_PLATFORM
#include "esp_log.h"
#include "esp_timer.h"
#define MELDEN(...) ESP_LOGI("ns_lesezeichen", __VA_ARGS__)
#else
#define MELDEN(...) NSLOG(netsurf, INFO, __VA_ARGS__)
#endif

#define MAX_VERLAUF 100
#define MAX_SAMMELN 400

static char ordner[200];
static bool bereit;

int64_t ns_ortszeit(int64_t utc); /* src/lib.rs */
void ns_ohne_js_lesen(void);     /* c/ohne_js.c */
void ns_ohne_js_vergessen(void);

/* gui.c-Kopie: Beschriftung des Knopfs „Merken“ */
void ns_merken_knopf_neu(void);
bool ns_liste_ist(const char *adresse);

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

bool ns_datei_ersetzen(const char *ziel)
{
	char neu[280];
	struct stat st;
	neu_pfad(neu, sizeof neu, ziel);
	if (stat(neu, &st) != 0 || st.st_size == 0 || !ganz_geschrieben(neu)) {
		MELDEN("%s nicht ersetzt (Speicher voll oder unvollständig)", ziel);
		remove(neu);
		return false;
	}
	remove(ziel);
	if (rename(neu, ziel) == 0)
		return true;
	MELDEN("%s nicht ersetzt (errno %d)", ziel, errno);
	return false;
}

bool ns_sichern(const char *ziel, const char *text, size_t lang); /* src/lib.rs */
size_t ns_sichern_wartet(const char *ziel, char *text, size_t platz);
void ns_sichern_abwarten(void);

/* Verlauf und Cookies: urldb.c (Kopie, build.rs) schreibt sie hiermit in den
 * Speicher, und das System bringt sie danach in den Flash. Das dauert am
 * Waveshare 3 bis 4 s; so lange hielt der Browser früher seinen Speicher fest,
 * obwohl sein Fenster zu war, und nach dem Laden einer Seite stand er still.
 * Fehlt der Platz dafür, schreibt er wie früher selbst. */
struct ns_datei {
	FILE *f; /* gelesen, oder doch selbst geschrieben */
	char *text;
	size_t lang, platz, gelesen;
	bool schreibt, fehler;
	char ziel[256];
};

static bool datei_selbst(struct ns_datei *d)
{
	char neu[280];
	neu_pfad(neu, sizeof neu, d->ziel);
	d->f = fopen(neu, "w");
	if (d->f == NULL || (d->lang > 0 && fwrite(d->text, 1, d->lang, d->f) != d->lang))
		d->fehler = true;
	free(d->text);
	d->text = NULL;
	return !d->fehler;
}

struct ns_datei *ns_datei_auf(const char *name, const char *art)
{
	struct ns_datei *d = calloc(1, sizeof *d);
	if (d == NULL)
		return NULL;
	snprintf(d->ziel, sizeof d->ziel, "%s", name);
	d->schreibt = art[0] == 'w';
	if (d->schreibt)
		return d;
	/* Der Browser war eben erst offen: Der neue Stand ist noch unterwegs */
	d->lang = ns_sichern_wartet(name, NULL, 0);
	if (d->lang > 0) {
		d->text = malloc(d->lang);
		if (d->text != NULL && ns_sichern_wartet(name, d->text, d->lang) == d->lang)
			return d;
		free(d->text);
		d->text = NULL;
		d->lang = 0;
		ns_sichern_abwarten();
	}
	d->f = fopen(name, art);
	if (d->f == NULL) {
		free(d);
		return NULL;
	}
	return d;
}

int ns_datei_druck(struct ns_datei *d, const char *form, ...)
{
	va_list a;
	int n = -1;
	if (d->f == NULL && !d->fehler) {
		size_t frei = d->platz - d->lang, platz = d->platz > 0 ? d->platz : 4096;
		char *t;
		va_start(a, form);
		n = vsnprintf(d->text != NULL ? d->text + d->lang : NULL, frei, form, a);
		va_end(a);
		if (n >= 0 && (size_t)n < frei) {
			d->lang += n;
			return n;
		}
		while (n >= 0 && platz - d->lang <= (size_t)n)
			platz *= 2;
		t = n >= 0 ? realloc(d->text, platz) : NULL;
		if (t != NULL) {
			d->text = t;
			d->platz = platz;
			va_start(a, form);
			n = vsnprintf(t + d->lang, platz - d->lang, form, a);
			va_end(a);
			d->lang += n;
			return n;
		}
		datei_selbst(d);
	}
	if (d->f != NULL && !d->fehler) {
		va_start(a, form);
		n = vfprintf(d->f, form, a);
		va_end(a);
	}
	d->fehler |= n < 0;
	return n;
}

char *ns_datei_zeile(char *s, int n, struct ns_datei *d)
{
	const char *ab, *ende;
	size_t l = d->lang - d->gelesen;
	if (d->f != NULL)
		return fgets(s, n, d->f);
	if (n < 2 || l == 0)
		return NULL;
	ab = d->text + d->gelesen;
	if (l > (size_t)n - 1)
		l = (size_t)n - 1;
	ende = memchr(ab, '\n', l);
	if (ende != NULL)
		l = (size_t)(ende - ab) + 1;
	memcpy(s, ab, l);
	s[l] = '\0';
	d->gelesen += l;
	return s;
}

/* Verlauf und Cookies kommen gleich nacheinander, und während der Verlauf in
 * den Flash geht, wartet jede Frage an das Dateisystem (Waveshare: bis 1,3 s,
 * so lange endete der Browser nicht). Für beide genügt eine. */
static uint64_t frei_eben(const char *ziel)
{
#ifdef ESP_PLATFORM
	static uint64_t frei;
	static int64_t wann;
	int64_t jetzt = esp_timer_get_time();
	if (wann == 0 || jetzt - wann > 3000000) {
		frei = platz_frei(ziel);
		wann = jetzt;
	}
	return frei;
#else
	return platz_frei(ziel);
#endif
}

int ns_datei_zu(struct ns_datei *d)
{
	if (d->schreibt && d->f == NULL && !d->fehler && d->lang > 0) {
		uint64_t frei = frei_eben(d->ziel);
		if (frei < PLATZ_RESERVE || frei - PLATZ_RESERVE < d->lang)
			MELDEN("%s nicht ersetzt (Speicher voll)", d->ziel);
		else if (!ns_sichern(d->ziel, d->text, d->lang))
			datei_selbst(d);
	}
	if (d->f != NULL && fclose(d->f) != 0)
		d->fehler = true;
	if (d->schreibt && d->f != NULL) {
		char neu[280];
		neu_pfad(neu, sizeof neu, d->ziel);
		if (d->fehler)
			remove(neu);
		else
			ns_datei_ersetzen(d->ziel);
	}
	free(d->text);
	free(d);
	return 0;
}

static void wiederherstellen(const char *ziel)
{
	char neu[280];
	struct stat st;
	if (ns_sichern_wartet(ziel, NULL, 0) > 0)
		return; /* `.neu` entsteht gerade */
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

/* Kleine Textdatei im Datenordner (c/ohne_js.c): zum Lesen öffnen (NULL:
 * gibt es nicht) bzw. ganz neu schreiben; ohne Text ist sie weg */
FILE *ns_daten_lesen(const char *name)
{
	char p[256];
	if (!pfad(p, sizeof p, name))
		return NULL;
	wiederherstellen(p);
	return fopen(p, "rb");
}

void ns_daten_schreiben(const char *name, const char *text)
{
	char p[256], neu[280];
	FILE *f;
	if (!pfad(p, sizeof p, name))
		return;
	if (text[0] == '\0') {
		remove(p);
		return;
	}
	neu_pfad(neu, sizeof neu, p);
	f = fopen(neu, "wb");
	if (f == NULL)
		return;
	fputs(text, f);
	fclose(f);
	ns_datei_ersetzen(p);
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
	ns_ohne_js_lesen();
}

static nserror lz_ordner_rein(void *ctx, const char *title)
{
	(void)ctx;
	(void)title;
	return NSERROR_OK;
}

static nserror lz_ordner_raus(void *ctx)
{
	(void)ctx;
	return NSERROR_OK;
}

/* nur das erste Lesezeichen */
static nserror lz_erstes(void *ctx, struct nsurl *url, const char *title)
{
	(void)title;
	*(nsurl **)ctx = nsurl_ref(url);
	return NSERROR_UNKNOWN;
}

/* Nach netsurf_init: Adress-Datenbank laden, Lesezeichen anlegen */
void ns_daten_start(void)
{
	char p[256];
	bool da = false;
	struct stat st;
	nserror e;
	if (pfad(p, sizeof p, "Adressen"))
		wiederherstellen(p);
	/* (Vom letzten Mal vielleicht noch unterwegs: Dann gibt es die Datei
	 * beim ersten Mal noch nicht, und beim Ersetzen kurz nicht) */
	if (pfad(p, sizeof p, "Adressen") && (ns_sichern_wartet(p, NULL, 0) > 0 || stat(p, &st) == 0))
		urldb_load(p);
	if (pfad(p, sizeof p, "Lesezeichen")) {
		wiederherstellen(p);
		/* (eine leere Datei ergäbe NetSurfs Beispiele) */
		da = stat(p, &st) == 0 && st.st_size > 0;
		if (!da) {
			/* erste Benutzung: leere Liste */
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
	/* Ohne Datei legt NetSurf Lesezeichen auf seine eigenen Seiten an */
	for (int i = 0; bereit && !da && i < 8; i++) {
		nsurl *u = NULL;
		hotlist_iterate(&u, lz_ordner_rein, lz_erstes, lz_ordner_raus);
		if (u == NULL)
			break;
		hotlist_remove_url(u);
		nsurl_unref(u);
	}
	MELDEN("Datenordner %s, Lesezeichen %s (%d)", ordner[0] ? ordner : "(keiner)", bereit ? "bereit" : "FEHLER", (int)e);
}

static void adressen_speichern(void)
{
	char p[256];
	if (pfad(p, sizeof p, "Adressen"))
		urldb_save(p);
}

/* Beim Beenden (gui.c-Kopie, statt urldb_save_cookies) und zwischendurch:
 * Cookies atomar in den Datenordner; ohne Ordner wie bisher nach
 * cookie_jar */
static void cookies_speichern(void)
{
	char p[256];
	if (pfad(p, sizeof p, "Cookies"))
		urldb_save_cookies(p);
	else if (nsoption_charp(cookie_jar) != NULL)
		urldb_save_cookies(nsoption_charp(cookie_jar));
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
void ns_downloads_ende(void); /* c/download.c */


void ns_daten_ende(void)
{
	ns_downloads_ende();
	if (!test_ohne_speichern())
		adressen_speichern();
	if (bereit) {
		hotlist_fini();
		bereit = false;
	}
}

/* Adresse der angezeigten bzw. ladenden Seite; steht dort ein Fehler, die
 * Adresse, zu der er gehört */
nsurl *ns_js_adresse(const struct browser_window *bw); /* c/js_quickjs.c */

nsurl *ns_seite_adresse(struct browser_window *bw)
{
	if (bw->internal_nav && bw->loading_parameters.url != NULL)
		return bw->loading_parameters.url;
	if (bw->current_content != NULL)
		return ns_js_adresse(bw);
	return bw->loading_content != NULL ? hlcache_handle_get_url(bw->loading_content) : NULL;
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
	nsurl *u = bw != NULL ? ns_seite_adresse(bw) : NULL;
	return bereit && u != NULL && merkbar(u) && hotlist_has_url(u);
}

/* Knopf „Merken“: Seite in die Lesezeichen bzw. wieder heraus */
void ns_lesezeichen_umschalten(struct browser_window *bw)
{
	nsurl *u;
	if (bw == NULL)
		return;
	if (!bereit || (u = ns_seite_adresse(bw)) == NULL || !merkbar(u)) {
		MELDEN("Merken: nicht möglich (bereit %d)", bereit);
		ns_meldung_nicht(bw->window, deutsch() ? "Diese Seite lässt sich nicht merken" : "This page cannot be bookmarked");
		return;
	}
	if (hotlist_has_url(u)) {
		hotlist_remove_url(u);
		MELDEN("Lesezeichen entfernt: %s", nsurl_access(u));
		ns_meldung_kurz(bw->window, deutsch() ? "Lesezeichen entfernt" : "Bookmark removed");
	} else {
		nserror e = hotlist_add_url(u);
		MELDEN("Lesezeichen gemerkt: %s (%d)", nsurl_access(u), (int)e);
		if (e == NSERROR_OK)
			ns_meldung_kurz(bw->window, deutsch() ? "Lesezeichen gespeichert" : "Bookmark saved");
		else
			ns_meldung_nicht(bw->window, deutsch() ? "Lesezeichen nicht gespeichert" : "Bookmark not saved");
	}
	ns_merken_knopf_neu();
}

/* n Byte von `s` als Text einer Seite; `aus` nimmt die Stücke */
static void als_html(void (*aus)(void *pw, const char *s, size_t n), void *pw, const char *s, size_t n)
{
	while (n > 0) {
		size_t k = 0;
		while (k < n && strchr("<>&\"", s[k]) == NULL)
			k++;
		if (k > 0)
			aus(pw, s, k);
		if (k < n) {
			const char *e = s[k] == '<' ? "&lt;" : s[k] == '>' ? "&gt;" : s[k] == '&' ? "&amp;" : "&quot;";
			aus(pw, e, strlen(e));
			k++;
		}
		s += k;
		n -= k;
	}
}

/* --------------------------------------------------- Startseite */

/* So viele Lesezeichen stehen dort (zwei Reihen im kleinen Fenster), ihre
 * Titel höchstens so lang (Zeichen) */
#define START_LZ 6
#define START_TITEL 22

struct start {
	struct fetch_about_context *ctx;
	bool aus; /* abgebrochen */
	unsigned n;
};

static void start_stueck(void *pw, const char *s, size_t n)
{
	struct start *z = pw;
	if (!z->aus)
		z->aus = fetch_about_senddata(z->ctx, (const uint8_t *)s, n) != NSERROR_OK;
}

static void start_text(struct start *z, const char *s)
{
	start_stueck(z, s, strlen(s));
}

static void start_knopf(struct start *z, const char *adresse, const char *titel)
{
	size_t l = strlen(titel), n = 0;
	for (unsigned i = 0; i < START_TITEL && n < l; i++)
		n = utf8_next(titel, l, n);
	start_text(z, "<a href=\"");
	als_html(start_stueck, z, adresse, strlen(adresse));
	start_text(z, "\">");
	als_html(start_stueck, z, titel, n);
	start_text(z, n < l ? "…</a>\n" : "</a>\n");
}

static nserror start_lz(void *ctx, struct nsurl *url, const char *title)
{
	struct start *z = ctx;
	if (z->n++ < START_LZ)
		start_knopf(z, nsurl_access(url), title != NULL && title[0] != '\0' ? title : nsurl_access(url));
	return NSERROR_OK;
}

/* about.c-Kopie: about:welcome. Passt in jedes Fenster ohne zu rollen. */
bool ns_startseite_senden(struct fetch_about_context *ctx);
bool ns_startseite_senden(struct fetch_about_context *ctx)
{
	struct start z = { ctx, false, 0 };
	bool de = deutsch();
	fetch_about_set_http_code(ctx, 200);
	/* (nach jedem neuen Lesezeichen eine andere) */
	if (fetch_about_send_header(ctx, "Content-Type: text/html; charset=utf-8") || fetch_about_send_header(ctx, "Cache-Control: no-cache"))
		return false;
	start_text(&z, "<!DOCTYPE html>\n<html><head><title>");
	start_text(&z, de ? "Startseite" : "Home");
	start_text(&z,
		   "</title><style>\n"
		   "body { margin: 0; padding-top: 11vh; background: #f3f6fb; font-family: sans-serif; color: #101624; text-align: center; }\n"
		   "input.feld { width: 56%; font-size: 1.1em; padding: 10px 16px; border: 1px solid #c9d1de; border-radius: 21px; background: white; }\n"
		   "input.knopf { margin-left: 6px; font-size: 1.1em; padding: 10px 22px; border: 1px solid #1364e0; border-radius: 21px; background: #1364e0; color: white; font-weight: bold; }\n"
		   "p { color: #4c5464; font-size: 0.85em; margin: 10px 0 12px 0; }\n"
		   "a { display: inline-block; margin: 3px 4px; padding: 10px 16px; background: white; border: 1px solid #dbe1eb; border-radius: 12px; color: #1364e0; text-decoration: none; }\n"
		   "@media (prefers-color-scheme: dark) {\n"
		   "body { background: #121a2a; color: #f4f6fa; }\n"
		   "input.feld { background: #1c2638; border-color: #3a4861; color: #f4f6fa; }\n"
		   "p { color: #b4bccb; }\n"
		   "a { background: #1c2638; border-color: #2d394f; color: #8fb9ff; }\n"
		   "}\n"
		   "</style></head><body>\n"
		   "<form action=\"about:welcome\"><input class=\"feld\" type=\"text\" name=\"q\"><input class=\"knopf\" type=\"submit\" value=\"");
	start_text(&z, de ? "Suchen" : "Search");
	start_text(&z, "\"></form>\n<p>");
	start_text(&z, de ? "Adresse eingeben oder mit DuckDuckGo suchen" : "Enter an address or search with DuckDuckGo");
	start_text(&z, "</p>\n<div>");
	if (bereit)
		hotlist_iterate(&z, lz_ordner_rein, start_lz, lz_ordner_raus);
	if (z.n == 0) {
		start_knopf(&z, de ? "https://de.wikipedia.org/" : "https://en.wikipedia.org/", "Wikipedia");
		start_knopf(&z, "https://lite.duckduckgo.com/lite/", "DuckDuckGo Lite");
		start_knopf(&z, de ? "https://www.srf.ch/" : "https://www.bbc.com/news", de ? "SRF" : "BBC News");
	}
	start_text(&z, "</div>\n");
	if (z.n == 0)
		start_text(&z, de ? "<p>Hier stehen später deine Lesezeichen (Stern oben).</p>\n" : "<p>Your bookmarks will appear here (star above).</p>\n");
	start_text(&z, "</body></html>\n");
	if (!z.aus)
		fetch_about_send_finished(ctx);
	return !z.aus;
}

/* Suchfeld der Startseite: wie die Adressleiste. `q` ist der Text, wie ihn
 * das Formular verschickt. */
static void start_suche(struct browser_window *bw, const char *q)
{
	char *t = strdup(q), *klar = NULL;
	nsurl *u;
	if (t == NULL)
		return;
	for (char *c = t; *c != '\0'; c++)
		if (*c == '+')
			*c = ' ';
	if (url_unescape(t, 0, NULL, &klar) == NSERROR_OK && ns_eingabe_zu_url(klar, &u) == NSERROR_OK) {
		browser_window_navigate(bw, u, NULL, BW_NAVIGATE_HISTORY, NULL, NULL, NULL);
		nsurl_unref(u);
	}
	free(klar);
	free(t);
}

/* --------------------------------------------------- Seite „Liste“ */

static void in_datei(void *pw, const char *s, size_t n)
{
	fwrite(s, 1, n, pw);
}

static void html_text(FILE *f, const char *s)
{
	als_html(in_datei, f, s, strlen(s));
}

/* Knopf rechts, der etwas löscht oder fragt */
static void knopf(FILE *f, const char *art, const char *ziel, const char *text)
{
	fprintf(f, "<a class=\"%s\" href=\"about:liste-", art);
	html_text(f, ziel);
	fprintf(f, "\">%s</a>\n", text);
}

static void eintrag(FILE *f, nsurl *u, const char *titel, const char *zusatz)
{
	lwc_string *host = nsurl_get_component(u, NSURL_HOST);
	/* Lesezeichen haben daneben einen Knopf */
	fprintf(f, "<a class=\"e%s\" href=\"", zusatz == NULL ? " l" : "");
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

static nserror lz_adresse(void *ctx, struct nsurl *url, const char *title)
{
	struct liste_ctx *l = ctx;
	char ziel[2100];
	snprintf(ziel, sizeof ziel, "weg?%s", nsurl_access(url));
	knopf(l->f, "k m", ziel, deutsch() ? "Entfernen" : "Remove");
	eintrag(l->f, url, title, NULL);
	l->n++;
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

/* Fragt die Liste gerade, ob der Verlauf weg soll? */
static bool fragt;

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
	fputs("body { background: #f3f6fb; color: #101624; }\n"
	      "a.e, a.k { background: white; border-color: #dbe1eb; color: #1364e0; }\n"
	      "a.k { color: #c0262d; }\n"
	      "span.u, p.leer { color: #4c5464; }\n"
	      "@media (prefers-color-scheme: dark) {\n"
	      "body { background: #121a2a; color: #f4f6fa; }\n"
	      "a.e, a.k { background: #1c2638; border-color: #2d394f; color: #8fb9ff; }\n"
	      "a.k { color: #ff9a94; }\n"
	      "span.u, p.leer { color: #b4bccb; }\n"
	      "}\n",
	      f);
	fputs("body { margin: 0; padding: 0 14px 14px 14px; font-family: sans-serif; }\n"
	      "h1 { margin: 14px 0 0 0; font-size: 1.5em; }\n"
	      "h2 { margin: 6px 0 0 0; padding: 12px 0; font-size: 1.1em; }\n"
	      "a.e { display: block; margin: 6px 0; padding: 9px 14px; border-width: 1px; border-style: solid; border-radius: 12px; "
	      "text-decoration: none; font-weight: bold; }\n"
	      "a.l { margin: 0 122px 6px 0; }\n"
	      "a.k { float: right; width: 84px; margin: 0 0 0 8px; padding: 12px 14px; border-width: 1px; border-style: solid; "
	      "border-radius: 12px; text-align: center; text-decoration: none; }\n"
	      "a.m { margin-top: 6px; }\n"
	      "a.nein { color: inherit; }\n"
	      "p.frage { margin: 0; padding: 13px 0; }\n"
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
	besuche = calloc(MAX_SAMMELN, sizeof *besuche);
	n_besuche = 0;
	if (besuche != NULL)
		urldb_iterate_entries(besuch_sammeln);
	if (n_besuche != 0 && !fragt)
		knopf(f, "k", "frage", de ? "Löschen" : "Clear");
	fputs("<h2>", f);
	fputs(de ? "Verlauf" : "History", f);
	fputs("</h2>\n", f);
	if (n_besuche != 0 && fragt) {
		knopf(f, "k", "leeren", de ? "Löschen" : "Clear");
		knopf(f, "k nein", "nein", de ? "Abbrechen" : "Cancel");
		fputs(de ? "<p class=\"frage\">Den ganzen Verlauf löschen?</p>\n" : "<p class=\"frage\">Clear the whole history?</p>\n", f);
	}
	if (besuche != NULL) {
		qsort(besuche, n_besuche, sizeof *besuche, neueste_zuerst);
		for (i = 0; i < n_besuche; i++) {
			if (i < MAX_VERLAUF) {
				char wann[32];
				/* die Systemuhr geht nach UTC, die Zone kennt der Kern */
				time_t ort = (time_t)ns_ortszeit(besuche[i].zuletzt);
				struct tm *t = gmtime(&ort);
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

/* Adresse der Liste, sobald es sie gibt */
static char liste_adresse[300];

bool ns_liste_ist(const char *adresse)
{
	return liste_adresse[0] != '\0' && strcmp(adresse, liste_adresse) == 0;
}

/* Knopf „Liste“: Liste schreiben und öffnen */
void ns_liste_oeffnen(struct browser_window *bw)
{
	char datei[256], adresse[300];
	nsurl *u;
	if (bw == NULL)
		return;
	adressen_speichern();
	fragt = false;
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
		snprintf(liste_adresse, sizeof liste_adresse, "%s", nsurl_access(u));
		browser_window_navigate(bw, u, NULL, BW_NAVIGATE_HISTORY, NULL, NULL, NULL);
		nsurl_unref(u);
	}
}

static bool vergessen(struct nsurl *url, const struct url_data *d)
{
	if (d->visits != 0)
		urldb_reset_url_visit_data(url);
	return true;
}

/* browser_window.c-Kopie: Adressen, die nichts laden, sondern etwas tun (die
 * Knöpfe der Liste, das Suchfeld der Startseite). Sie gelten nur von dort:
 * Ein Link auf einer fremden Seite soll nichts löschen und keine Dateien
 * öffnen. */
bool ns_eigene_adresse(struct browser_window *bw, struct nsurl *url);
bool ns_eigene_adresse(struct browser_window *bw, struct nsurl *url)
{
	const char *a = nsurl_access(url);
	char datei[256];
	nsurl *da, *u;
	if (strncmp(a, "about:", 6) != 0)
		return false;
	while (bw->parent != NULL)
		bw = bw->parent;
	da = ns_seite_adresse(bw);
	if (strncmp(a, "about:welcome?q=", 16) == 0) {
		if (da != NULL && strncmp(nsurl_access(da), "about:welcome", 13) == 0)
			start_suche(bw, a + 16);
		return true;
	}
	if (strncmp(a, "about:liste-", 12) != 0)
		return false;
	a += 12;
	if (da == NULL || !ns_liste_ist(nsurl_access(da)))
		return true;
	if (strncmp(a, "weg?", 4) == 0 && nsurl_create(a + 4, &u) == NSERROR_OK) {
		hotlist_remove_url(u);
		nsurl_unref(u);
		ns_merken_knopf_neu();
	} else if (strcmp(a, "leeren") == 0) {
		urldb_iterate_entries(vergessen);
		adressen_speichern();
		ns_ohne_js_vergessen();
	}
	fragt = strcmp(a, "frage") == 0;
	if (liste_schreiben(datei, sizeof datei))
		ns_an_ort_neu(bw->window);
	return true;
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
