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
#include "utils/nsoption.h"
#include "content/fetch.h"
#include "content/fetchers.h"
#include "content/urldb.h"
#include <nsutils/base64.h>
#include <nsutils/time.h>

#include "transport.h"
#include "meldung.h"
#ifdef ESP_PLATFORM
#include "esp_log.h"
#include "esp_timer.h"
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
	const char *methode;
	char *kopfzeilen;
	char *koerper;
	size_t koerper_n;
	long status;
	char *location;
	bool seite;    /* eine Seite, kein Teil davon */
	char *bereich; /* K283: Name des geschützten Bereichs (401, „Basic“) */
	struct ns_transport *t;
	bool html;     /* Content-Type text/html (B10: Grenze) */
	size_t menge;  /* Bytes des Körpers bisher */
	struct {
		uint64_t letzte; /* die letzten acht Zeichen, klein */
		uint8_t wo, art, ende, zitat, innen;
		bool gleich, stil;
		size_t rest; /* so viel darf der `<style>` noch */
		uint32_t kopf;   /* Bytes seit `<header>`, 0: ausserhalb */
		uint16_t tiefe;  /* so tief im weggelassenen Teil */
		int8_t auf;      /* welches Element beginnt gerade (K_AUF) */
		uint8_t was, zu; /* welches wegfällt; sein Ende-Tag bis hier */
	} skript; /* Stelle in ohne_skripte() */
	bool ohne; /* der Text von Skripten fiel weg */
	unsigned elemente, fotos; /* ns_elemente, ns_fotos vor dem ersten Stück */
	uint64_t wartet_ab; /* html_wartet() */
#ifdef ESP_PLATFORM
	int64_t ab_us, rechnen_us; /* seit dem ersten Byte; davon in NetSurf */
#endif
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
 * wird abgeschnitten, sobald weniger als NS_HTML_RESERVE und
 * NS_HTML_JE_ELEMENT für jedes Element frei ist (Platz für Kästen, Layout und
 * Bilder danach), höchstens NS_HTML_MAX_STANDARD. Am
 * PC (64 Bit) ist der freie Heap unbegrenzt – dort greift das nie. Tests:
 * NS_HTML_MIN_TEST / NS_HTML_RESERVE_TEST; NS_HTML_MAX setzt wie bisher
 * eine feste Grenze (dann ohne Heap-Regel). */
#ifndef NS_HTML_MIN
#define NS_HTML_MIN (128u * 1024u)
#endif
/* Z24: längste Cookie-Zeile einer Anfrage (passt mit den übrigen Kopfzeilen
 * in den Sendepuffer des Transports, c/transport_esp.c PUFFER_TX) */
bool ns_deutsch(void); /* c/meldung.c */
#ifndef COOKIE_MAX
#define COOKIE_MAX 8000u
#endif
/* Gemessen am 26.12. (32 Bit, sechs grosse Seiten): Kästen, Stile und Layout
 * brauchen nach dem HTML rund 1 KB je Element. Je Byte HTML schwankt es viel
 * stärker: „Schweiz“ hat neun Elemente je KB, eine Nachrichtenseite mit Daten
 * für Skripte zwei. Was fehlt, fängt
 * ns_kasten_voll() auf (c/spaet.c); dazu die Reserve fürs Scrollen. (Wartend
 * auf die Stylesheets: html_wartet) */
#ifndef NS_HTML_RESERVE
#define NS_HTML_RESERVE (1024u * 1024u)
#define NS_HTML_JE_ELEMENT 900u
#endif
/* So viel brauchen die Stylesheets einer grossen Seite (Wikipedia: 2,7 MB).
 * Am Waveshare kamen sie erst nach 343 KB HTML an; dann passte beides nicht
 * mehr. Wird es sonst knapp, wartet das HTML auf sie, höchstens so lange. */
#define NS_HTML_STILE (2800u * 1024u)
#define NS_HTML_WARTET_MS 6000u
/* Eine Seite mit so vielen `<picture>` lebt von ihren Fotos: Diesen Platz
 * brauchen sie zum Entpacken. Sonst stand ein langer Text ohne ein einziges
 * Bild da (stern.de am Waveshare). */
#define NS_HTML_FOTOS_AB 4u
#define NS_HTML_FOTOS (2048u * 1024u)
extern unsigned ns_elemente, ns_fotos; /* bisher angelegt (dom_parser_kopie) */

size_t ns_programm_frei(void); /* netsurf/src/lib.rs */
bool ns_ohne_js(struct nsurl *url); /* c/ohne_js.c */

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
 * Speicherfehler (c/ohne_js.c) sinkt die feste HTML-Grenze dieser Adresse,
 * bis die Seite passt; unter NS_HTML_KUERZEN_MIN gibt es die Fehlerseite.
 * Wie weit, sagt der Speicher, den das Empfangene brauchte: Es soll um
 * NS_HTML_MEHR_FREI mehr übrig bleiben als beim letzten Mal (mindestens die
 * Hälfte und höchstens 7/8 des HTML). */
#define NS_HTML_MEHR_FREI (1024u * 1024u)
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
	size_t anfang, frei; /* Heap vor dem ersten und dem letzten Stück */
	bool ganz; /* alles da, nichts abgeschnitten */
} mengen[MENGEN];
static unsigned mengen_naechste;

bool ns_abruf_kuerzen(nsurl *u);
size_t ns_abruf_grenze(nsurl *u);
size_t ns_ohne_skripte(uint8_t *d, size_t n);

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

/* Platz von `u` in mengen[], MENGEN: keiner */
static unsigned menge_von(nsurl *u)
{
	unsigned i;
	for (i = 0; i < MENGEN && !gleich(mengen[i].url, u); i++)
		;
	return i;
}

/* `n` Bytes sind gekommen, `menge` mit ihnen */
static void menge_merken(nsurl *u, size_t menge, size_t n)
{
	unsigned i = menge_von(u);
	if (i == MENGEN) {
		i = mengen_naechste++ % MENGEN;
		merken(&mengen[i].url, u);
	}
	mengen[i].menge = menge;
	mengen[i].frei = ns_programm_frei();
	mengen[i].ganz = false;
	if (menge == n)
		mengen[i].anfang = mengen[i].frei;
}

/* Kam das HTML von `u` ganz an (und soll es ganz bleiben)? Ein grosses lädt
 * besser neu: ohne den Text seiner Skripte und nur, soweit der Speicher reicht
 * (theguardian.com, 1 MB: aus dem Zwischenspeicher blieb die Seite leer) */
#define NS_HTML_HALTEN (512u * 1024u)
bool ns_abruf_ganz(nsurl *u);

bool ns_abruf_ganz(nsurl *u)
{
	const unsigned i = menge_von(u);
	return i < MENGEN && mengen[i].ganz && mengen[i].menge <= NS_HTML_HALTEN && ns_abruf_grenze(u) == 0;
}

/* feste Grenze für `u` aus einem früheren Speicherfehler (0 = keine) */
size_t ns_abruf_grenze(nsurl *u)
{
	return gleich(streng_url, u) ? streng_grenze : 0;
}

/* nach einem Speicherfehler: Grenze für `u` senken; false = schon zu
 * klein, nicht weiter kürzen */
bool ns_abruf_kuerzen(nsurl *u)
{
	const unsigned i = menge_von(u);
	size_t basis = ns_abruf_grenze(u), neu;
	if (basis == 0 && i < MENGEN)
		basis = mengen[i].menge;
	neu = basis / 2;
	if (neu < NS_HTML_KUERZEN_MIN)
		return false;
	if (i < MENGEN && mengen[i].anfang > mengen[i].frei) {
		const size_t kb = (mengen[i].anfang - mengen[i].frei) / 1024; /* brauchte das HTML */
		if (kb > 2 * NS_HTML_MEHR_FREI / 1024)
			neu = basis - (size_t)((uint64_t)basis * (NS_HTML_MEHR_FREI / 1024) / kb);
		if (neu > basis - basis / 8)
			neu = basis - basis / 8;
	}
	merken(&streng_url, u);
	streng_grenze = neu;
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
bool ns_alte_seite_weg(nsurl *u); /* c/tabs.c */

/* Darf das HTML nach `menge` Bytes mit `elemente` nicht weiter wachsen? (Seinen
 * Text gibt ns_kasten_voll() her, wenn es knapp wird.) */
static bool html_heap_knapp(size_t menge, unsigned elemente, unsigned fotos)
{
	const size_t kaesten = (size_t)elemente * NS_HTML_JE_ELEMENT;
	if (!html_nach_heap())
		return false;
	/* Notreserve aufgebraucht: kein weiteres HTML (c/spaet.c) */
	if (!ns_notreserve_da())
		return true;
	return menge > umgebung("NS_HTML_MIN_TEST", NS_HTML_MIN) &&
	       ns_programm_frei() < umgebung("NS_HTML_RESERVE_TEST", NS_HTML_RESERVE + (kaesten > menge ? kaesten - menge : 0) +
					     (fotos >= NS_HTML_FOTOS_AB ? umgebung("NS_HTML_FOTOS_TEST", NS_HTML_FOTOS) : 0));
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

/* Der nächste Abruf ist eine Seite, kein Teil davon (Kopie von llcache.c) */
bool ns_abruf_seite;

/* K283: Name und Passwort mitschicken, die für diesen Teil des Servers
 * eingegeben wurden (Seite about:query/auth von NetSurf). Sie stehen nur im
 * Speicher des Browsers. */
static bool ausweisen(struct abruf *a, size_t *kn)
{
	const char *wer = urldb_get_auth_details(a->url, NULL);
	uint8_t *b64 = NULL;
	size_t n = 0;
	bool ok;
	nsurl *ordner;
	/* (NetSurf merkt sie sich für „/a/“, nicht für „/a/bild.png“) */
	if (wer == NULL && nsurl_join(a->url, ".", &ordner) == NSERROR_OK) {
		wer = urldb_get_auth_details(ordner, NULL);
		nsurl_unref(ordner);
	}
	if (wer == NULL)
		return true;
	if (nsu_base64_encode_alloc((const uint8_t *)wer, strlen(wer), &b64, &n) != NSUERROR_OK)
		return false;
	ok = anhaengen_s(&a->kopfzeilen, kn, "Authorization: Basic ") && anhaengen(&a->kopfzeilen, kn, b64, n) &&
	     anhaengen_s(&a->kopfzeilen, kn, "\r\n");
	free(b64);
	return ok;
}

/* „WWW-Authenticate: Basic realm="Router"“: den Namen merken. (Andere
 * Verfahren wie Digest nicht: Dann steht da, was der Server dazu schreibt.) */
static void bereich_merken(struct abruf *a, const char *w)
{
	const char *r;
	size_t n = 0;
	for (; *w != '\0' && strncasecmp(w, "Basic", 5) != 0; w++)
		;
	if (*w == '\0' || (w[5] != ' ' && w[5] != '\0') || a->bereich != NULL)
		return;
	for (r = w; *r != '\0' && strncasecmp(r, "realm=", 6) != 0; r++)
		;
	r += *r != '\0' ? 6 : 0;
	r += *r == '"' ? 1 : 0;
	a->bereich = calloc(1, 65);
	/* (NetSurf setzt ihn ungeprüft in seine Seite) */
	for (; a->bereich != NULL && *r != '\0' && *r != '"' && n < 64; r++)
		if (strchr("<>&'%", *r) == NULL)
			a->bereich[n++] = *r;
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
	a->seite = ns_abruf_seite;
	a->methode = post_urlenc != NULL || post_multipart != NULL ? "POST" : "GET";
	/* Kopfzeilen von NetSurf (Accept, If-Modified-Since …) */
	for (; headers != NULL && *headers != NULL; headers++) {
		if (!anhaengen_s(&a->kopfzeilen, &kn, *headers) || !anhaengen_s(&a->kopfzeilen, &kn, "\r\n"))
			goto fehler;
	}
	if (!anhaengen_s(&a->kopfzeilen, &kn, "Accept-Language: de, en;q=0.7\r\n"))
		goto fehler;
	/* K270: Ohne „text/html“ antwortet crates.io auch auf seine Startseite
	 * mit 404. (fetch/XHR mit eigenen Köpfen setzt es selbst.) */
	if ((post_urlenc == NULL || post_urlenc[0] != '\1') &&
	    !anhaengen_s(&a->kopfzeilen, &kn, ns_abruf_seite ? "Accept: text/html,application/xhtml+xml,*/*;q=0.8\r\n" : "Accept: */*\r\n"))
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
	if ((post_urlenc == NULL || post_urlenc[0] != '\1') && !ausweisen(a, &kn))
		goto fehler;
	if (post_urlenc != NULL && post_urlenc[0] == '\1') {
		/* fetch/XHR mit eigenen Köpfen (g_abruf in c/js_quickjs.c) */
		static const char *const METHODEN[] = { "POST", "PUT", "PATCH", "DELETE" };
		const char *z = strchr(post_urlenc, '\n'), *e = z != NULL ? strstr(z, "\r\n\r\n") : NULL;
		/* (ohne Köpfe kommt die Leerzeile gleich) */
		e = z != NULL && strncmp(z + 1, "\r\n", 2) == 0 ? z + 1 : e != NULL ? e + 2 : NULL;
		if (e == NULL)
			goto fehler;
		a->methode = "GET"; /* auch für HEAD, wie ohne eigene Köpfe */
		for (unsigned i = 0; i < sizeof METHODEN / sizeof *METHODEN; i++)
			if (strncmp(post_urlenc + 1, METHODEN[i], (size_t)(z - post_urlenc) - 1) == 0)
				a->methode = METHODEN[i];
		z++;
		a->post = true;
		a->koerper = strdup(e + 2);
		a->koerper_n = strlen(e + 2);
		if (a->koerper == NULL || !anhaengen(&a->kopfzeilen, &kn, z, (size_t)(e - z)))
			goto fehler;
		/* (nicht, wenn die Seite sich selbst ausweist) */
		while (z < e && strncasecmp(z, "Authorization:", 14) != 0)
			z = strchr(z, '\n') + 1;
		if (z >= e && !ausweisen(a, &kn))
			goto fehler;
	} else if (post_urlenc != NULL) {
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
		a->t = ns_transport_starten(nsurl_access(a->url), a->methode, a->kopfzeilen, a->koerper,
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
	free(a->bereich);
	lwc_string_unref(a->schema);
	nsurl_unref(a->url);
	free(a);
}

/* Was gerade gemeldet wird, ist ohne den Text der Skripte (llcache.c-Kopie) */
bool ns_skripte_weg;

/* Rückruf an NetSurf; danach kann der Abruf abgebrochen sein */
static void melden(struct abruf *a, fetch_msg *m)
{
	a->gesperrt = true;
	ns_skripte_weg = a->ohne;
	fetch_send_callback(m, a->griff);
	ns_skripte_weg = false;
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
	} else if (a->status == 401 && l > 17 && strncasecmp(text, "WWW-Authenticate:", 17) == 0) {
		bereich_merken(a, text + 17);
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
	/* Teile einer Seite fragen nicht, sie holen sich nur, was schon da ist */
	if (a->bereich != NULL && (a->seite || urldb_get_auth_details(a->url, a->bereich) != NULL)) {
		m.type = FETCH_AUTH;
		m.data.auth.realm = a->bereich;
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

/* Lädt eine Seite ohne JavaScript, kommt der Text ihrer `<script>` nicht erst
 * in den Speicher: Oft ist er länger als alles Lesbare, und davor wurde die
 * Seite abgeschnitten. Kürzt `d` an Ort und Stelle, auch über Stücke hinweg;
 * was als Ende beginnt und keines ist, bleibt stehen und stört nicht. In
 * Kommentaren, Attributen, `<title>`, `<textarea>` und `<style>` beginnt kein
 * Skript. */
enum { AUSSEN, KOMMENTAR, NAME, MARKE, INHALT, SKRIPT };

/* Soviel behält ein `<style>`. edition.cnn.com bringt eines mit 3 MB; gelesen
 * wäre es sechsmal so gross. Ohne den Rest steht wenigstens der Text da. */
#define NS_STIL_MAX (768u * 1024u)

/* Soviel behält ein `<header>`. Auf migrosbank.ch stecken darin 800 KB
 * zugeklappte Menüs, und vom Inhalt der Seite kam nichts mehr an. Danach
 * bleiben seine Kästen leer; ihre Tags bleiben, sonst läge der Inhalt im Menü. */
#define NS_KOPF_MAX (64u * 1024u)
static const char *const K_AUF[] = { "<div", "<ul", "<nav" };
static const char *const K_ZU[] = { "</div", "</ul", "</nav" };
static const char *const K_ENDE[] = { "</div>", "</ul>", "</nav>" };

/* Endet `w` mit `mit` (höchstens acht Zeichen)? */
static bool endet(uint64_t w, const char *mit)
{
	size_t n = strlen(mit);
	for (; n > 0 && (uint8_t)w == (uint8_t)mit[n - 1]; w >>= 8)
		n--;
	return n == 0;
}

static size_t ohne_skripte(struct abruf *a, uint8_t *d, size_t n)
{
	static const char ZU[] = "</script";
	size_t i, aus = 0;
	for (i = 0; i < n; i++) {
		const uint8_t c = d[i], klein = c >= 'A' && c <= 'Z' ? c | 32 : c;
		const uint64_t davor = a->skript.letzte, w = davor << 8 | klein;
		const bool fort = a->skript.tiefe > 0;
		bool weg = false;
		int k;
		a->skript.letzte = w;
		switch (a->skript.wo) {
		case AUSSEN:
			if (c == '-' && endet(w, "<!--"))
				a->skript.wo = KOMMENTAR;
			else if ((uint8_t)davor == '<' && klein >= 'a' && klein <= 'z')
				a->skript.wo = NAME;
			else if (c == '>' && a->skript.kopf != 0) {
				if (endet(davor, "</header"))
					a->skript.kopf = a->skript.tiefe = 0;
				else if (fort && endet(davor, K_ZU[a->skript.was]))
					a->skript.tiefe--;
			}
			break;
		case KOMMENTAR:
			if (c == '>' && endet(w, "-->"))
				a->skript.wo = AUSSEN;
			break;
		case NAME:
			if (c > ' ' && c != '/' && c != '>')
				break;
			/* (`<scripts>` ist keines) */
			a->skript.art = endet(davor, "<script") ? SKRIPT :
					endet(davor, "<title") || endet(davor, "<style") || endet(davor, "textarea") ? INHALT : AUSSEN;
			a->skript.stil = endet(davor, "<style");
			a->skript.rest = umgebung("NS_STIL_MAX_TEST", NS_STIL_MAX);
			a->skript.auf = -1;
			for (k = 0; k < 3; k++)
				if (endet(davor, K_AUF[k]))
					a->skript.auf = k;
			if (a->skript.kopf == 0 && endet(davor, "<header"))
				a->skript.kopf = 1;
			if (fort && a->skript.auf == a->skript.was && a->skript.tiefe < UINT16_MAX)
				a->skript.tiefe++;
			a->skript.wo = MARKE;
			a->skript.ende = a->skript.zitat = a->skript.innen = 0;
			a->skript.gleich = false;
			/* fall through */
		case MARKE:
			if (a->skript.zitat != 0) {
				if (c == a->skript.zitat)
					a->skript.zitat = 0;
			} else if (c == '>') {
				a->skript.wo = a->skript.art;
				if (!fort && a->skript.kopf != 0 && a->skript.auf >= 0 && a->skript.kopf > umgebung("NS_KOPF_MAX_TEST", NS_KOPF_MAX)) {
					a->skript.was = (uint8_t)a->skript.auf;
					a->skript.tiefe = 1;
					a->skript.zu = 0;
				}
			} else if (c > ' ') {
				if (a->skript.gleich && (c == '"' || c == '\''))
					a->skript.zitat = c;
				a->skript.gleich = c == '=';
			}
			break;
		case INHALT:
			if (a->skript.stil) {
				/* der Anfang von `</style` bleibt, wie beim Skript, auch
				 * wenn die Grenze mitten hinein fällt */
				static const char STIL_ZU[] = "</style";
				a->skript.ende = klein == STIL_ZU[a->skript.ende] ? a->skript.ende + 1 : c == '<';
				if (a->skript.rest > 0)
					a->skript.rest--;
				else
					weg = a->skript.ende == 0;
				if (a->skript.ende == 7)
					a->skript.ende = 0;
			}
			if (c == 'e' || c == 'E' ? endet(w, "</title") || endet(w, "</style") || endet(w, "/textare") : false)
				a->skript.wo = AUSSEN;
			break;
		default:
			/* in `<!-- -->` darf es selbst eines schreiben */
			if (c == '-' && endet(w, "<!--"))
				a->skript.innen = 1;
			else if (c == '>' && endet(w, "-->"))
				a->skript.innen = 0;
			else if (a->skript.innen == 1 && klein == 't' && endet(w, "<script"))
				a->skript.innen = 2;
			a->skript.ende = klein == ZU[a->skript.ende] ? a->skript.ende + 1 : c == '<';
			weg = a->skript.ende == 0 || a->skript.innen == 2;
			if (a->skript.ende == 8) {
				a->skript.ende = 0;
				if (a->skript.innen == 2)
					a->skript.innen = 1;
				else
					a->skript.wo = AUSSEN;
			}
		}
		if (fort) {
			/* (das Ende-Tag ist nie länger als das Weggelassene) */
			if (K_ENDE[a->skript.was][a->skript.zu] != 0)
				d[aus++] = (uint8_t)K_ENDE[a->skript.was][a->skript.zu++];
		} else if (!weg) {
			d[aus++] = c;
			a->skript.kopf += a->skript.kopf != 0;
		}
	}
	return aus;
}

/* eine ganze Seite auf einmal (llcache.c-Kopie) */
size_t ns_ohne_skripte(uint8_t *d, size_t n)
{
	struct abruf a = { 0 };
	return ohne_skripte(&a, d, n);
}

/* für Tests: ohne_skripte() über d[0..n) in Stücken von `stueck` Bytes */
size_t ns_ohne_skripte_text(uint8_t *d, size_t n, size_t stueck);

size_t ns_ohne_skripte_text(uint8_t *d, size_t n, size_t stueck)
{
	struct abruf a = { 0 };
	size_t i, m, aus = 0;
	for (i = 0; i < n; i += stueck) {
		m = ohne_skripte(&a, d + i, n - i < stueck ? n - i : stueck);
		memmove(d + aus, d + i, m);
		aus += m;
	}
	return aus;
}

/* Laufen auf dieser Seite keine Skripte, auch weil sie überall aus sind? */
static bool skriptlos(nsurl *u)
{
	return ns_ohne_js(u) || !nsoption_bool(enable_javascript);
}

/* Ereignisse eines Abrufs verarbeiten; true = Abruf beendet */
static bool verarbeiten(struct abruf *a)
{
	struct ns_transport_ereignis e;
	fetch_msg m;
	char statuszeile[48];
	int runden = 0;
	size_t runde_n = 0;
	if (a->t == NULL) {
		if (a->abgebrochen)
			return true;
		m.type = FETCH_ERROR;
		m.data.error = ns_deutsch() ? "Abruf nicht gestartet (zu wenig Speicher)" : "Request not started (not enough memory)";
		melden(a, &m);
		return true;
	}
	/* je Abfragen höchstens einige Ereignisse: andere Abrufe und das
	 * Zeichnen kommen auch dran. HTML in kleinen Stücken: NetSurf liest es
	 * erst danach ein (llcache), alles Gesammelte auf einmal. Kam es schnell,
	 * stand der Browser sekundenlang, und html_heap_knapp sah den Speicher
	 * noch nicht, den der Rest gleich braucht. */
	while (runden++ < 64 && runde_n < (a->html ? 32u * 1024u : 256u * 1024u) && !a->abgebrochen) {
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
			/* (der Puffer gehört bis zum nächsten Ereignis uns) */
			size_t n = a->html && skriptlos(a->url) ? ohne_skripte(a, (uint8_t *)e.daten, e.n) : e.n;
			a->ohne |= n < e.n;
			bool zu_gross = grenze != 0 && a->menge + n > grenze;
			if (zu_gross)
				n = grenze > a->menge ? grenze - a->menge : 0;
			/* Y2: Heap knapp – dieses Stück noch, dann Schluss */
			if (a->menge == 0)
				a->elemente = ns_elemente, a->fotos = ns_fotos;
			if (!zu_gross && a->html && html_heap_knapp(a->menge, ns_elemente - a->elemente, ns_fotos - a->fotos) &&
			    (!ns_alte_seite_weg(a->url) || html_heap_knapp(a->menge, ns_elemente - a->elemente, ns_fotos - a->fotos))) {
				zu_gross = true;
				grenze = a->menge + n;
			}
#ifdef ESP_PLATFORM
			/* Y2: Messkurve HTML-Menge gegen freien Heap (je 128 KB) */
			if (a->html && (a->menge >> 17) != ((a->menge + n) >> 17))
				ESP_LOGI("ns_abruf", "HTML %u KB nach %d ms, davon %d gerechnet; Heap frei %u KB", (unsigned)((a->menge + n) / 1024),
					 (int)((esp_timer_get_time() - a->ab_us) / 1000), (int)(a->rechnen_us / 1000),
					 (unsigned)(ns_programm_frei() / 1024));
#endif
			a->menge += n;
			runde_n += n;
			if (a->html)
				menge_merken(a->url, a->menge, n);
			/* Q2.4: geladene Menge für „Lädt …“ */
			ns_meldung_bytes(n);
			if (n > 0) {
				m.type = FETCH_DATA;
				m.data.header_or_data.buf = e.daten;
				m.data.header_or_data.len = n;
#ifdef ESP_PLATFORM
				int64_t jetzt = esp_timer_get_time();
				if (a->ab_us == 0)
					a->ab_us = jetzt;
				melden(a, &m);
				a->rechnen_us += esp_timer_get_time() - jetzt;
#else
				melden(a, &m);
#endif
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
				ESP_LOGI("ns_abruf", "HTML ganz: %u KB nach %d ms, davon %d gerechnet: %s", (unsigned)(a->menge / 1024),
					 (int)((esp_timer_get_time() - a->ab_us) / 1000), (int)(a->rechnen_us / 1000), nsurl_access(a->url));
#endif
			if (a->html && menge_von(a->url) < MENGEN)
				mengen[menge_von(a->url)].ganz = true;
			if (a->menge == 0 && a->status / 100 != 3)
				ns_meldung_leer(a->url, a->status);
			m.type = FETCH_FINISHED;
			melden(a, &m);
			return true;
		case NS_T_FEHLER:
			/* Von der Seite ist schon etwas da: zeigen, mit Hinweis,
			 * statt der Fehlerseite. Die leere Kopfzeile sagt der
			 * llcache.c-Kopie, dass sie nicht aufzuheben ist. */
			if (a->html && a->menge > 1024) {
				ns_meldung_abgeschnitten(0);
				m.type = FETCH_HEADER;
				m.data.header_or_data.buf = (const uint8_t *)"";
				m.data.header_or_data.len = 0;
				melden(a, &m);
				if (!a->abgebrochen) {
					m.type = FETCH_FINISHED;
					melden(a, &m);
				}
				return true;
			}
			m.type = FETCH_ERROR;
			m.data.error = e.text != NULL ? e.text : "NoMemory";
			melden(a, &m);
			return true;
		}
	}
	return a->abgebrochen;
}

/* Mit dem nächsten Stück der Seite warten, bis ihre Stylesheets da sind? (Ohne
 * JavaScript lädt daneben kaum etwas anderes; mit wartet sie auf Skripte.) */
static bool html_wartet(struct abruf *a)
{
	uint64_t jetzt = 0;
	if (!a->html || a->menge <= NS_HTML_MIN || a->fertig || a->abgebrochen || alle == a && a->next == NULL ||
	    !html_nach_heap() || !skriptlos(a->url) ||
	    ns_programm_frei() >= NS_HTML_RESERVE + NS_HTML_STILE + (size_t)(ns_elemente - a->elemente) * NS_HTML_JE_ELEMENT)
		return false;
	nsu_getmonotonic_ms(&jetzt);
	if (a->wartet_ab == 0)
		a->wartet_ab = jetzt;
	return jetzt - a->wartet_ab < NS_HTML_WARTET_MS;
}

static void abruf_abfragen(lwc_string *schema)
{
	struct abruf *a, *next;
	bool gleich;
	for (a = alle; a != NULL; a = next) {
		next = a->next;
		if (a->gesperrt || lwc_string_caseless_isequal(a->schema, schema, &gleich) != lwc_error_ok || !gleich)
			continue;
		if (html_wartet(a))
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
