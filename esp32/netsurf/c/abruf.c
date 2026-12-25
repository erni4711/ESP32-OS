/* ESP32-OS, B2: Abrufer für http und https in NetSurf (statt curl).
 *
 * Bedient NetSurfs Abruf-Schnittstelle (content/fetchers.h) wie der
 * curl-Abrufer: Kopfzeilen einzeln als FETCH_HEADER (zuerst die
 * Statuszeile), dann FETCH_DATA und FETCH_FINISHED; 304 → FETCH_NOTMODIFIED,
 * 3xx mit Location → FETCH_REDIRECT (NetSurf folgt selbst und löst relative
 * Ziele auf), nur-2xx-Abrufe → Fehler „Not2xx“. Cookies: „Cookie:“ aus der
 * Cookie-Ablage von NetSurf (urldb), „Set-Cookie:“ zurück über
 * fetch_set_cookie. POST: urlkodiert oder multipart/form-data (auch
 * Dateien). Die Übertragung macht der Transport (c/transport.h).
 *
 * Eingebunden über fetch_curl_register(): content/fetch.c ruft sie mit
 * WITH_CURL auf (nur diese Datei wird mit WITH_CURL übersetzt, build.rs).
 */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include <libwapcaplet/libwapcaplet.h>

#include "utils/errors.h"
#include "utils/log.h"
#include "utils/messages.h"
#include "utils/nsurl.h"
#include "utils/corestrings.h"
#include "utils/useragent.h"
#include "content/fetch.h"
#include "content/fetchers.h"
#include "content/urldb.h"

#include "transport.h"
#include "meldung.h"
#ifdef ESP_PLATFORM
#include "esp_log.h"
#endif

struct abruf {
	struct abruf *next;
	struct fetch *griff;
	nsurl *url;
	lwc_string *schema;
	bool nur_2xx;
	bool abgebrochen;
	bool gesperrt; /* in einem Rückruf (Wiedereintritt) */
	bool fertig;   /* Ende gemeldet, nur noch freigeben */
	bool post;
	char *kopfzeilen;
	char *koerper;
	size_t koerper_n;
	long status;
	char *location;
	struct ns_transport *t;
	bool html;     /* Content-Type text/html (B10: Grenze) */
	size_t menge;  /* Bytes des Körpers bisher */
};

/* B10: HTML-Dokumente werden abgeschnitten, bevor sie den Heap sprengen:
 * der Box-Baum einer Seite braucht ein Vielfaches ihres HTML; mit 780 KB
 * (tagesschau.de) lief der 10-MB-Heap des Browsers voll und der Browser
 * stürzte ab. Abgeschnitten wird der Rest der Seite, der Anfang erscheint.
 * Bis Y2 fest nach 512 KB, jetzt nach freiem Heap (unten); am Board
 * höchstens NS_HTML_MAX_STANDARD, am PC ohne Grenze, für Tests per
 * Umgebung NS_HTML_MAX. */
#ifndef NS_HTML_MAX_STANDARD
#ifdef ESP_PLATFORM
#define NS_HTML_MAX_STANDARD (4u * 1024u * 1024u)
#else
#define NS_HTML_MAX_STANDARD 0u
#endif
#endif

/* Y2: Statt fester 512 KB entscheidet der freie Heap des Browsers: NetSurf
 * parst das HTML schon beim Empfang, der Heap zeigt also, was DOM und
 * Seite bisher brauchen. Mindestens NS_HTML_MIN kommt immer an; darüber
 * wird abgeschnitten, sobald weniger als NS_HTML_RESERVE frei ist (Platz
 * für CSS, Layout und Bilder danach), höchstens NS_HTML_MAX_STANDARD. Am
 * PC (64 Bit) ist der freie Heap unbegrenzt – dort greift das nie. Tests:
 * NS_HTML_MIN_TEST / NS_HTML_RESERVE_TEST; NS_HTML_MAX setzt wie bisher
 * eine feste Grenze (dann ohne Heap-Regel). */
#ifndef NS_HTML_MIN
#define NS_HTML_MIN (512u * 1024u)
#endif
/* Z24: längste Cookie-Zeile einer Anfrage (passt mit den übrigen Kopfzeilen
 * in den Sendepuffer des Transports, c/transport_esp.c PUFFER_TX) */
bool ns_deutsch(void); /* c/meldung.c */
#ifndef COOKIE_MAX
#define COOKIE_MAX 8000u
#endif
/* Reserve aus Board-Messungen (13.12., Waveshare): nach dem HTML kommen
 * für CSS und Layout noch rund 2,5 MB dazu, danach braucht Scrollen Platz
 * (Wikipedia „RISC-V“ ohne JavaScript: 776 KB HTML angenommen bei 4 MB
 * Reserve, nach dem Layout 1,6 MB frei, beim ersten Scrollen Heap voll –
 * am Board beendet der Kern das Programm dann) */
#ifndef NS_HTML_RESERVE
#define NS_HTML_RESERVE (5632u * 1024u)
#endif

size_t ns_programm_frei(void); /* netsurf/src/lib.rs */

static unsigned gekuerzt;

static size_t umgebung(const char *name, size_t standard)
{
	const char *e = getenv(name);
	return e != NULL && e[0] != '\0' ? (size_t)strtoul(e, NULL, 10) : standard;
}

static size_t html_max(void)
{
	return umgebung("NS_HTML_MAX", NS_HTML_MAX_STANDARD);
}

/* Heap-Regel aktiv (keine feste Grenze per NS_HTML_MAX gesetzt)? */
static bool html_nach_heap(void)
{
	const char *e = getenv("NS_HTML_MAX");
	return e == NULL || e[0] == '\0';
}

/* Y2 (Board 13.12., Wikipedia „RISC-V“ ohne JavaScript, Läufe ws5–ws7):
 * auch ohne JavaScript scheiterte die Seite am Speicher (Fehler 20 im
 * Box-Aufbau), zuerst bei 324 KB, mit der Heap-Regel ab dem ersten Byte
 * noch bei 280 KB – Seite und Layout entstehen erst nach dem Empfang, beim
 * Empfang ist noch viel frei. Am PC (i686) braucht dieselbe Seite bis
 * 280 KB HTML 11,2 MB Heap, das Board hat 10,5 MB. Darum: nach jedem
 * Speicherfehler (c/ohne_js.c) halbiert sich die feste HTML-Grenze dieser
 * Adresse (zuerst die Hälfte des Empfangenen), bis die Seite passt; unter
 * NS_HTML_KUERZEN_MIN gibt es die Fehlerseite. */
#ifndef NS_HTML_KUERZEN_MIN
#define NS_HTML_KUERZEN_MIN (64u * 1024u)
#endif
static nsurl *streng_url;
static size_t streng_grenze;
/* empfangenes HTML je Adresse (Menge). Z24: die letzten MENGEN Adressen
 * statt nur der letzten – empfing dazwischen ein anderer Tab oder ein
 * Iframe HTML, fand ns_abruf_kuerzen keine Menge (Fehlerseite statt
 * gekürztem Neuladen) */
#define MENGEN 8
static struct {
	nsurl *url;
	size_t menge;
} mengen[MENGEN];
static unsigned mengen_naechste;

bool ns_abruf_kuerzen(nsurl *u);
size_t ns_abruf_grenze(nsurl *u);

static void merken(nsurl **ziel, nsurl *u)
{
	if (*ziel != NULL)
		nsurl_unref(*ziel);
	*ziel = u != NULL ? nsurl_ref(u) : NULL;
}

static bool gleich(nsurl *a, nsurl *b)
{
	return a != NULL && b != NULL && nsurl_compare(a, b, NSURL_COMPLETE);
}

static void menge_merken(nsurl *u, size_t menge)
{
	unsigned i;
	for (i = 0; i < MENGEN; i++) {
		if (gleich(mengen[i].url, u)) {
			mengen[i].menge = menge;
			return;
		}
	}
	i = mengen_naechste++ % MENGEN;
	merken(&mengen[i].url, u);
	mengen[i].menge = menge;
}

static size_t menge_von(nsurl *u)
{
	for (unsigned i = 0; i < MENGEN; i++)
		if (gleich(mengen[i].url, u))
			return mengen[i].menge;
	return 0;
}

/* feste Grenze für `u` aus einem früheren Speicherfehler (0 = keine) */
size_t ns_abruf_grenze(nsurl *u)
{
	return gleich(streng_url, u) ? streng_grenze : 0;
}

/* nach einem Speicherfehler: Grenze für `u` halbieren; false = schon zu
 * klein, nicht weiter kürzen */
bool ns_abruf_kuerzen(nsurl *u)
{
	size_t basis = ns_abruf_grenze(u);
	if (basis == 0)
		basis = menge_von(u);
	if (basis / 2 < NS_HTML_KUERZEN_MIN)
		return false;
	merken(&streng_url, u);
	streng_grenze = basis / 2;
	return true;
}

/* für Tests: feste Grenze `grenze` für die Adresse `url` (NULL löscht) */
void ns_abruf_grenze_text(const char *url, size_t grenze);

void ns_abruf_grenze_text(const char *url, size_t grenze)
{
	nsurl *u = NULL;
	if (url != NULL && nsurl_create(url, &u) != NSERROR_OK)
		u = NULL;
	merken(&streng_url, u);
	streng_grenze = grenze;
	if (u != NULL)
		nsurl_unref(u);
}

/* für Tests (Z24): ns_abruf_kuerzen bzw. ns_abruf_grenze für eine
 * Adresse als Text */
bool ns_abruf_kuerzen_text(const char *url);
size_t ns_abruf_grenze_von_text(const char *url);

bool ns_abruf_kuerzen_text(const char *url)
{
	nsurl *u;
	bool r;
	if (nsurl_create(url, &u) != NSERROR_OK)
		return false;
	r = ns_abruf_kuerzen(u);
	nsurl_unref(u);
	return r;
}

size_t ns_abruf_grenze_von_text(const char *url)
{
	nsurl *u;
	size_t r;
	if (nsurl_create(url, &u) != NSERROR_OK)
		return 0;
	r = ns_abruf_grenze(u);
	nsurl_unref(u);
	return r;
}

bool ns_notreserve_da(void); /* c/spaet.c */

/* Darf das HTML über `menge` Bytes hinaus wachsen? */
static bool html_heap_knapp(size_t menge)
{
	if (!html_nach_heap())
		return false;
	/* Notreserve aufgebraucht: kein weiteres HTML (c/spaet.c) */
	if (!ns_notreserve_da())
		return true;
	return menge > umgebung("NS_HTML_MIN_TEST", NS_HTML_MIN) &&
	       ns_programm_frei() < umgebung("NS_HTML_RESERVE_TEST", NS_HTML_RESERVE);
}

/* Y2: laufende Abrufe (Takt-Protokoll am Board) */
unsigned ns_abruf_aktiv(void);

/* für Tests: Anzahl abgeschnittener HTML-Dokumente */
unsigned ns_abruf_gekuerzt(void)
{
	return gekuerzt;
}

static struct abruf *alle;

/* ------------------------------------------------------------ Hilfen */

/* Zeichenkette ans Ende anhängen (realloc), false bei Speichermangel */
static bool anhaengen(char **s, size_t *n, const char *teil, size_t l)
{
	char *neu = realloc(*s, *n + l + 1);
	if (neu == NULL)
		return false;
	memcpy(neu + *n, teil, l);
	*n += l;
	neu[*n] = '\0';
	*s = neu;
	return true;
}

static bool anhaengen_s(char **s, size_t *n, const char *teil)
{
	return anhaengen(s, n, teil, strlen(teil));
}

/* Inhalt einer lokalen Datei (Datei-Upload) */
static bool datei_anhaengen(char **s, size_t *n, const char *pfad)
{
	FILE *f = fopen(pfad, "rb");
	char puffer[1024];
	size_t l;
	bool ok = true;
	if (f == NULL)
		return true; /* fehlende Datei: leerer Inhalt wie bei curl */
	while (ok && (l = fread(puffer, 1, sizeof puffer, f)) > 0)
		ok = anhaengen(s, n, puffer, l);
	fclose(f);
	return ok;
}

/* Z24: Feld- bzw. Dateiname im Teilkopf maskiert anhängen (wie die
 * Browser: " → %22, CR → %0D, LF → %0A), sonst bricht ein Name mit
 * Anführungszeichen oder Zeilenende den Kopf */
static bool name_anhaengen(char **s, size_t *n, const char *name)
{
	for (; name != NULL && *name != '\0'; name++) {
		const char *ersatz = *name == '"' ? "%22" : *name == '\r' ? "%0D" : *name == '\n' ? "%0A" : NULL;
		if (!(ersatz != NULL ? anhaengen_s(s, n, ersatz) : anhaengen(s, n, name, 1)))
			return false;
	}
	return true;
}

/* multipart/form-data: Körper und Typ mit Grenze. Z24: Teilkopf stückweise
 * (vorher in einem 512-Byte-Puffer: ein langer Name schnitt das
 * abschliessende Leerzeilenpaar ab, der Wert landete im Kopf) */
static bool multipart(const struct fetch_multipart_data *teil, char **koerper, size_t *n, char *kopf, size_t kopf_max)
{
	const char *grenze = "----esp32os-netsurf-7d3a91f0";
	char z[128];
	for (; teil != NULL; teil = teil->next) {
		snprintf(z, sizeof z, "--%s\r\nContent-Disposition: form-data; name=\"", grenze);
		if (!anhaengen_s(koerper, n, z) || !name_anhaengen(koerper, n, teil->name))
			return false;
		if (teil->file) {
			if (!anhaengen_s(koerper, n, "\"; filename=\"") || !name_anhaengen(koerper, n, teil->value) ||
			    !anhaengen_s(koerper, n, "\"\r\nContent-Type: application/octet-stream\r\n\r\n") ||
			    !datei_anhaengen(koerper, n, teil->rawfile))
				return false;
		} else {
			if (!anhaengen_s(koerper, n, "\"\r\n\r\n") || !anhaengen_s(koerper, n, teil->value))
				return false;
		}
		if (!anhaengen_s(koerper, n, "\r\n"))
			return false;
	}
	snprintf(z, sizeof z, "--%s--\r\n", grenze);
	if (!anhaengen_s(koerper, n, z))
		return false;
	snprintf(kopf, kopf_max, "Content-Type: multipart/form-data; boundary=%s\r\n", grenze);
	return true;
}

/* ------------------------------------------------------------ Schnittstelle */

static bool abruf_init(lwc_string *schema)
{
	(void)schema;
	return true;
}

static void abruf_ende_schema(lwc_string *schema)
{
	(void)schema;
}

static bool abruf_annehmbar(const struct nsurl *url)
{
	(void)url;
	return true;
}

static void *abruf_setup(struct fetch *griff, struct nsurl *url, bool nur_2xx, bool downgrade_tls, const char *post_urlenc,
			 const struct fetch_multipart_data *post_multipart, const char **headers)
{
	struct abruf *a = calloc(1, sizeof *a);
	size_t kn = 0;
	char *cookie;
	(void)downgrade_tls;
	if (a == NULL)
		return NULL;
	a->griff = griff;
	a->url = nsurl_ref(url);
	a->schema = nsurl_get_component(url, NSURL_SCHEME);
	a->nur_2xx = nur_2xx;
	/* Kopfzeilen von NetSurf (Accept, If-Modified-Since …) */
	for (; headers != NULL && *headers != NULL; headers++) {
		if (!anhaengen_s(&a->kopfzeilen, &kn, *headers) || !anhaengen_s(&a->kopfzeilen, &kn, "\r\n"))
			goto fehler;
	}
	if (!anhaengen_s(&a->kopfzeilen, &kn, "Accept-Language: de, en;q=0.7\r\n"))
		goto fehler;
	/* Cookies aus der Ablage von NetSurf */
	cookie = urldb_get_cookie(url, true);
	/* Z24: höchstens COOKIE_MAX Zeichen (an einer Cookie-Grenze „; “
	 * gekürzt) – Kopfzeilen über den Sendepuffer des Transports liessen die
	 * Anfrage am Board ohne Ende der Kopfzeilen abgehen */
	if (cookie != NULL && strlen(cookie) > COOKIE_MAX) {
		char *g = cookie + COOKIE_MAX;
		while (g > cookie && !(g[0] == ';' && g[1] == ' '))
			g--;
		*g = '\0';
		NSLOG(netsurf, WARNING, "Cookie-Zeile auf %zu Zeichen gekürzt: %s", strlen(cookie), nsurl_access(url));
	}
	if (cookie != NULL) {
		/* ganz weggekürzt (ein Cookie über COOKIE_MAX): keine Zeile */
		bool ok = cookie[0] == '\0' ||
			  (anhaengen_s(&a->kopfzeilen, &kn, "Cookie: ") && anhaengen_s(&a->kopfzeilen, &kn, cookie) &&
			   anhaengen_s(&a->kopfzeilen, &kn, "\r\n"));
		free(cookie);
		if (!ok)
			goto fehler;
	}
	if (post_urlenc != NULL) {
		a->post = true;
		a->koerper = strdup(post_urlenc);
		a->koerper_n = strlen(post_urlenc);
		if (a->koerper == NULL ||
		    !anhaengen_s(&a->kopfzeilen, &kn, "Content-Type: application/x-www-form-urlencoded\r\n"))
			goto fehler;
	} else if (post_multipart != NULL) {
		char typ[160];
		a->post = true;
		if (!multipart(post_multipart, &a->koerper, &a->koerper_n, typ, sizeof typ) ||
		    !anhaengen_s(&a->kopfzeilen, &kn, typ))
			goto fehler;
	}
	return a;
fehler:
	free(a->kopfzeilen);
	free(a->koerper);
	lwc_string_unref(a->schema);
	nsurl_unref(a->url);
	free(a);
	return NULL;
}

unsigned ns_abruf_aktiv(void)
{
	unsigned n = 0;
	const struct abruf *a;
	for (a = alle; a != NULL; a = a->next)
		n++;
	return n;
}

static bool abruf_start(void *p)
{
	struct abruf *a = p;
	/* Z24: schon abgebrochen (Seite verlassen, solange der Abruf wartete):
	 * keine Verbindung aufbauen – das Abfragen räumt ihn ab (a->t bleibt
	 * NULL). Scheitert der Start (Speicher), meldet das Abfragen einen
	 * Fehler; „false“ reihte den Abruf wieder ein und, lief sonst nichts,
	 * fragte ihn niemand mehr ab („Lädt …“ ohne Ende). */
	if (!a->abgebrochen)
		a->t = ns_transport_starten(nsurl_access(a->url), a->post ? "POST" : "GET", a->kopfzeilen, a->koerper,
					    a->koerper_n, user_agent_string());
	a->next = alle;
	alle = a;
	return true;
}

static void abruf_abbrechen(void *p)
{
	struct abruf *a = p;
	/* aufräumen im Abfragen (die Liste darf sich im Rückruf nicht ändern) */
	a->abgebrochen = true;
#ifdef ESP_PLATFORM
	if (a->html)
		ESP_LOGI("ns_abruf", "HTML abgebrochen nach %u KB: %s", (unsigned)(a->menge / 1024), nsurl_access(a->url));
#endif
}

static void abruf_freigeben(void *p)
{
	struct abruf *a = p;
	struct abruf **pp;
	for (pp = &alle; *pp != NULL; pp = &(*pp)->next) {
		if (*pp == a) {
			*pp = a->next;
			break;
		}
	}
	if (a->t != NULL)
		ns_transport_freigeben(a->t);
	free(a->kopfzeilen);
	free(a->koerper);
	free(a->location);
	lwc_string_unref(a->schema);
	nsurl_unref(a->url);
	free(a);
}

/* Rückruf an NetSurf; danach kann der Abruf abgebrochen sein */
static void melden(struct abruf *a, fetch_msg *m)
{
	a->gesperrt = true;
	fetch_send_callback(m, a->griff);
	a->gesperrt = false;
}

static void kopf_melden(struct abruf *a, const char *text)
{
	fetch_msg m;
	size_t l = strlen(text);
	m.type = FETCH_HEADER;
	m.data.header_or_data.buf = (const uint8_t *)text;
	m.data.header_or_data.len = l;
	melden(a, &m);
	if (l > 13 && strncasecmp(text, "Content-Type:", 13) == 0) {
		const char *w = text + 13;
		while (*w == ' ' || *w == '\t')
			w++;
		a->html = strncasecmp(w, "text/html", 9) == 0;
	}
	if (l > 9 && strncasecmp(text, "Location:", 9) == 0) {
		const char *w = text + 9;
		while (*w == ' ' || *w == '\t')
			w++;
		free(a->location);
		a->location = strdup(w);
	} else if (l > 11 && strncasecmp(text, "Set-Cookie:", 11) == 0) {
		const char *w = text + 11;
		while (*w == ' ' || *w == '\t')
			w++;
		fetch_set_cookie(a->griff, w);
	}
}

/* Kopf vollständig: Status auswerten. true = Abruf ist damit erledigt. */
static bool kopf_ende(struct abruf *a)
{
	fetch_msg m;
	if (a->status == 304 && !a->post) {
		m.type = FETCH_NOTMODIFIED;
		melden(a, &m);
		return true;
	}
	if (a->status >= 300 && a->status < 400 && a->location != NULL) {
		m.type = FETCH_REDIRECT;
		m.data.redirect = a->location;
		melden(a, &m);
		return true;
	}
	if (a->nur_2xx && (a->status < 200 || a->status > 299)) {
		m.type = FETCH_ERROR;
		m.data.error = messages_get("Not2xx");
		melden(a, &m);
		return true;
	}
	return false;
}

/* Ereignisse eines Abrufs verarbeiten; true = Abruf beendet */
static bool verarbeiten(struct abruf *a)
{
	struct ns_transport_ereignis e;
	fetch_msg m;
	char statuszeile[48];
	int runden = 0;
	if (a->t == NULL) {
		if (a->abgebrochen)
			return true;
		m.type = FETCH_ERROR;
		m.data.error = ns_deutsch() ? "Abruf nicht gestartet (zu wenig Speicher)" : "Request not started (not enough memory)";
		melden(a, &m);
		return true;
	}
	/* je Abfragen höchstens einige Ereignisse: andere Abrufe und das
	 * Zeichnen kommen auch dran */
	while (runden++ < 64 && !a->abgebrochen) {
		switch (ns_transport_holen(a->t, &e)) {
		case NS_T_NICHTS:
			return false;
		case NS_T_STATUS:
			a->status = e.status;
			fetch_set_http_code(a->griff, e.status);
			snprintf(statuszeile, sizeof statuszeile, "HTTP/1.1 %ld", e.status);
			kopf_melden(a, statuszeile);
			break;
		case NS_T_KOPF:
			kopf_melden(a, e.text);
			break;
		case NS_T_KOPF_ENDE:
			if (kopf_ende(a))
				return true;
			break;
		case NS_T_DATEN: {
			size_t grenze = a->html ? html_max() : 0;
			/* Y2: feste Grenze nach einem Speicherfehler dieser Adresse */
			if (a->html && ns_abruf_grenze(a->url) != 0 &&
			    (grenze == 0 || ns_abruf_grenze(a->url) < grenze))
				grenze = ns_abruf_grenze(a->url);
			size_t n = e.n;
			bool zu_gross = grenze != 0 && a->menge + n > grenze;
			if (zu_gross)
				n = grenze > a->menge ? grenze - a->menge : 0;
			/* Y2: Heap knapp – dieses Stück noch, dann Schluss */
			if (!zu_gross && a->html && html_heap_knapp(a->menge)) {
				zu_gross = true;
				grenze = a->menge + n;
			}
#ifdef ESP_PLATFORM
			/* Y2: Messkurve HTML-Menge gegen freien Heap (je 128 KB) */
			if (a->html && (a->menge >> 17) != ((a->menge + n) >> 17))
				ESP_LOGI("ns_abruf", "HTML %u KB, Heap frei %u KB", (unsigned)((a->menge + n) / 1024),
					 (unsigned)(ns_programm_frei() / 1024));
#endif
			a->menge += n;
			if (a->html)
				menge_merken(a->url, a->menge);
			/* Q2.4: geladene Menge für „Lädt …“ */
			ns_meldung_bytes(n);
			if (n > 0) {
				m.type = FETCH_DATA;
				m.data.header_or_data.buf = e.daten;
				m.data.header_or_data.len = n;
				melden(a, &m);
			}
			if (zu_gross) {
				/* Rest verwerfen, das Dokument gilt als vollständig */
				gekuerzt++;
				/* Q2.4: Hinweis „Seite zu gross“ nach dem Laden */
				ns_meldung_abgeschnitten(grenze);
				NSLOG(netsurf, WARNING, "HTML nach %zu Bytes abgeschnitten: %s", grenze, nsurl_access(a->url));
#ifdef ESP_PLATFORM
				ESP_LOGW("ns_abruf", "HTML nach %u KB abgeschnitten (Speicher): %s", (unsigned)(grenze / 1024),
					 nsurl_access(a->url));
#endif
				/* Z24: hat NetSurf im Daten-Rückruf abgebrochen (z. B.
				 * Speicher), kein „fertig“ hinterher */
				if (!a->abgebrochen) {
					m.type = FETCH_FINISHED;
					melden(a, &m);
				}
				return true;
			}
			break;
		}
		case NS_T_FERTIG:
#ifdef ESP_PLATFORM
			/* Y2: wie viel HTML ganz angekommen ist */
			if (a->html)
				ESP_LOGI("ns_abruf", "HTML ganz: %u KB: %s", (unsigned)(a->menge / 1024), nsurl_access(a->url));
#endif
			m.type = FETCH_FINISHED;
			melden(a, &m);
			return true;
		case NS_T_FEHLER:
			m.type = FETCH_ERROR;
			m.data.error = e.text;
			melden(a, &m);
			return true;
		}
	}
	return a->abgebrochen;
}

static void abruf_abfragen(lwc_string *schema)
{
	struct abruf *a, *next;
	bool gleich;
	for (a = alle; a != NULL; a = next) {
		next = a->next;
		if (a->gesperrt || lwc_string_caseless_isequal(a->schema, schema, &gleich) != lwc_error_ok || !gleich)
			continue;
		if (a->fertig || verarbeiten(a)) {
			/* NetSurf gibt den Abruf frei (ruft abruf_freigeben) */
			a->fertig = true;
			next = a->next;
			fetch_remove_from_queues(a->griff);
			fetch_free(a->griff);
		} else {
			/* Z24: ein Rückruf kann den bisher nächsten Abruf freigegeben
			 * (aus der Liste genommen) haben – neu lesen */
			next = a->next;
		}
	}
}

static const struct fetcher_operation_table ops = {
	.initialise = abruf_init,
	.acceptable = abruf_annehmbar,
	.setup = abruf_setup,
	.start = abruf_start,
	.abort = abruf_abbrechen,
	.free = abruf_freigeben,
	.poll = abruf_abfragen,
	.finalise = abruf_ende_schema,
};

/* Von content/fetch.c (WITH_CURL) beim Start gerufen: http und https */
nserror fetch_curl_register(void)
{
	nserror r = fetcher_add(lwc_string_ref(corestring_lwc_http), &ops);
	if (r != NSERROR_OK)
		return r;
	return fetcher_add(lwc_string_ref(corestring_lwc_https), &ops);
}
