/* ESP32-OS, Z74: QuickJS-ng mit einem Zugang zu seinen Unicode-Tabellen.
 *
 * NetSurf brauchte für internationale Domains (utils/idna.c) die Bibliothek
 * utf8proc – 295 KB im Abbild, fast nur Tabellen. QuickJS bringt dieselben
 * Angaben schon mit (String.prototype.normalize, reguläre Ausdrücke) und
 * kommt mit etwa 20 KB aus. Diese Datei übersetzt das unveränderte Amalgam
 * (spitze Klammern: aus dem Quellordner) und reicht drei Fragen durch; die
 * PC-Tests vergleichen die Antworten mit utf8proc (c/probe_unicode.c).
 *
 * Der Name bleibt gleich: CMakeLists.txt übersetzt „quickjs-amalgam.c“ auf
 * Grösse. `neu` ist ein realloc des Aufrufers (Grösse 0 = freigeben), damit
 * alles im Heap des Programms liegt.
 *
 * Die Systemuhr des Geräts geht nach UTC, und die C-Bibliothek kennt keine
 * Zone: `new Date()` zeigte auf Webseiten eine oder zwei Stunden zu wenig.
 * Die Ortszeit kommt darum vom Kern. (Der Name steht vor <time.h>, damit
 * auch die Deklaration dort passt; unter Windows fragt QuickJS das System.) */
#ifndef _WIN32
#define localtime_r ns_localtime_r
#endif
#include <stdbool.h>
bool ns_js_voll; /* c/js_quickjs.c hat eine Belegung abgelehnt */
void ns_zwischendurch(void); /* c/spaet.c */
bool ns_js_ohne_text; /* Quelltext der Funktionen beim Übersetzen nicht aufheben */
#include <quickjs-amalgam.c>

#ifndef _WIN32
int64_t ns_ortszeit(int64_t utc); /* src/lib.rs */

struct tm *ns_localtime_r(const time_t *restrict t, struct tm *restrict tm)
{
	time_t ort = (time_t)ns_ortszeit(*t);
	return gmtime_r(&ort, tm);
}
#endif

typedef void *ns_neu_fn(void *egal, void *alt, size_t n);

/* `c` gross (klein: 0) oder klein (1); liefert, wie viele Zeichen in
 * `aus` stehen (höchstens drei: ß wird SS) */
int ns_unicode_buchstabe(uint32_t *aus, uint32_t c, int klein)
{
	return lre_case_conv(aus, c, klein);
}

/* Kanonische kombinierende Klasse (9 = Virama) */
int ns_unicode_klasse(uint32_t c)
{
	return unicode_get_cc(c);
}

/* Allgemeine Kategorie M (Mn, Mc, Me)? Ohne Speicher: ja (der Aufrufer
 * weist die Domain dann ab). */
int ns_unicode_kombinierend(uint32_t c, ns_neu_fn *neu)
{
	CharRange r;
	int i, ja = 1;
	cr_init(&r, NULL, neu);
	if (unicode_general_category(&r, "M") == 0) {
		ja = 0;
		for (i = 0; i + 1 < r.len; i += 2) {
			if (c >= r.points[i] && c < r.points[i + 1]) {
				ja = 1;
				break;
			}
		}
	}
	cr_free(&r);
	return ja;
}

/* Normalform C von `n` Zeichen nach `ziel` (höchstens `platz` Zeichen);
 * liefert die Länge, negativ bei zu wenig Speicher oder Platz. */
int ns_unicode_nfc(const uint32_t *src, int n, uint32_t *ziel, int platz, ns_neu_fn *neu)
{
	uint32_t *r = NULL;
	int k = unicode_normalize(&r, src, n, UNICODE_NFC, NULL, neu);
	if (k > platz)
		k = -1;
	if (k > 0)
		memcpy(ziel, r, (size_t)k * sizeof *r);
	if (r != NULL)
		neu(NULL, r, 0);
	return k;
}
