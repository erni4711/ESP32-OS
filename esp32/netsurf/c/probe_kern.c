/* ESP32-OS, B1: Prüfungen des NetSurf-Kerns (PC-Tests): URLs (nsurl mit
 * IDNA) und Zeichensätze (utils/utf8.c über den iconv-Ersatz
 * in c/iconv.c). */
#include <stdlib.h>
#include <string.h>
#include "utils/errors.h"
#include "utils/corestrings.h"
#include "utils/nsurl.h"
#include "utils/utf8.h"

static int bereit;

static int kern_bereit(void)
{
	if (!bereit) {
		if (corestrings_init() != NSERROR_OK)
			return 0;
		bereit = 1;
	}
	return 1;
}

static long kopieren(const char *s, size_t n, char *aus, size_t max)
{
	if (n + 1 > max)
		return -2;
	memcpy(aus, s, n);
	aus[n] = '\0';
	return (long)n;
}

/* `rel` gegen `basis` auflösen (rel = NULL: nur `basis` normalisieren). */
long ns_probe_url(const char *basis, const char *rel, char *aus, size_t max)
{
	nsurl *b = NULL, *j = NULL;
	long r;
	if (!kern_bereit() || nsurl_create(basis, &b) != NSERROR_OK)
		return -1;
	if (rel != NULL) {
		nserror e = nsurl_join(b, rel, &j);
		nsurl_unref(b);
		if (e != NSERROR_OK)
			return -1;
		b = j;
	}
	r = kopieren(nsurl_access(b), strlen(nsurl_access(b)), aus, max);
	nsurl_unref(b);
	return r;
}

/* UTF-8 → `enc` (richtung 0) bzw. `enc` → UTF-8 (1) bzw. UTF-8 → HTML in
 * `enc` mit &#x…;-Ersatz (2). Liefert die Länge oder < 0. */
long ns_probe_zeichensatz(int richtung, const char *ein, size_t n, const char *enc, char *aus, size_t max)
{
	char *r = NULL;
	size_t l = 0;
	nserror e;
	long k;
	switch (richtung) {
	case 0:
		e = utf8_to_enc(ein, enc, n, &r);
		l = r ? strlen(r) : 0;
		break;
	case 1:
		e = utf8_from_enc(ein, enc, n, &r, &l);
		break;
	default:
		e = utf8_to_html(ein, enc, n, &r);
		l = r ? strlen(r) : 0;
		break;
	}
	if (e != NSERROR_OK || r == NULL)
		return -1;
	k = kopieren(r, l, aus, max);
	free(r);
	return k;
}

/* UTF-8 in Stücken durch den Eingabestrom von libparserutils (den Weg jeder
 * Seite und jedes Stylesheets); `stuecke`: Längen der Reihe nach, wiederholt */
#include <parserutils/input/inputstream.h>
long ns_probe_eingabe(const uint8_t *ein, size_t n, const uint8_t *stuecke, size_t m, char *aus, size_t max)
{
	parserutils_inputstream *s = NULL;
	size_t i = 0, k = 0, l = 0, z;
	const uint8_t *p;
	parserutils_error f = parserutils_inputstream_create("UTF-8", 0, NULL, &s);
	while (f == PARSERUTILS_OK && i <= n) {
		z = stuecke[k++ % m];
		z = z < n - i ? z : n - i;
		if (i < n)
			f = parserutils_inputstream_append(s, ein + i, z);
		else
			f = parserutils_inputstream_append(s, NULL, 0);
		i += i < n ? z : 1;
		while (f == PARSERUTILS_OK && parserutils_inputstream_peek(s, 0, &p, &z) == PARSERUTILS_OK) {
			for (size_t j = 0; j < z && l < max; j++)
				aus[l++] = (char)p[j];
			parserutils_inputstream_advance(s, z);
		}
	}
	if (s != NULL)
		parserutils_inputstream_destroy(s);
	return f == PARSERUTILS_OK ? (long)l : -1;
}

/* Extremtest 12.12.: Statustext bei vollem Speicher. strdup im Status
 * (desktop/browser_window.c) lieferte NULL, und NULL ging als Text an die
 * Oberfläche (am Board strcmp(NULL) in fbtk_set_text). Füllt den Heap, setzt
 * den Status und meldet, ob die Oberfläche je NULL bekam. 0 = gut,
 * 1 = NULL weitergegeben, 2 = Speicher liess sich nicht füllen. */
#include "netsurf/types.h"
#include "netsurf/browser_window.h"
#include "netsurf/window.h"
#include "netsurf/content.h"
#include "desktop/browser_private.h"
#include "desktop/gui_internal.h"

static int status_aufrufe, status_null;

static void status_merken(struct gui_window *g, const char *text)
{
	(void)g;
	status_aufrufe++;
	if (text == NULL)
		status_null++;
}

int ns_probe_status_ohne_speicher(void)
{
	struct gui_window_table fenster;
	struct netsurf_table tabelle;
	struct netsurf_table *alt = guit;
	struct browser_window *bw = calloc(1, sizeof *bw);
	void *liste = NULL;
	size_t groesse;
	int voll = 0;

	if (bw == NULL)
		return 2;
	memset(&fenster, 0, sizeof fenster);
	memset(&tabelle, 0, sizeof tabelle);
	fenster.set_status = status_merken;
	tabelle.window = &fenster;
	guit = &tabelle;

	/* Heap bis auf den letzten Block füllen (verkettet im Block selbst) */
	for (groesse = 1u << 20; groesse >= sizeof(void *); groesse /= 2) {
		void *p;
		while ((p = malloc(groesse)) != NULL) {
			*(void **)p = liste;
			liste = p;
		}
	}
	/* Gegenprobe: ein kurzer Text passt wirklich nicht mehr */
	{
		char *t = strdup("Seite wird geladen");
		if (t == NULL)
			voll = 1;
		free(t);
	}
	browser_window_set_status(bw, "Seite wird geladen");

	while (liste != NULL) {
		void *n = *(void **)liste;
		free(liste);
		liste = n;
	}
	/* mit Speicher: Status kommt an */
	browser_window_set_status(bw, "fertig");
	guit = alt;
	free(bw->status.text);
	free(bw);

	if (!voll)
		return 2;
	if (status_null != 0 || status_aufrufe != 1)
		return 1;
	return 0;
}
