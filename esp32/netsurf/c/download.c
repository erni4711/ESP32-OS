/* ESP32-OS (B8): Downloads. Was NetSurf nicht anzeigen kann (z. B. ZIP,
 * PDF, application/octet-stream), speichert es in den Download-Ordner
 * (ns_download_ordner, c/lesezeichen.c: am Board /daten/Downloads); die
 * Meldungsleiste des Tabs zeigt Beginn, Fortschritt, Ende und Fehler.
 * Gibt es die Datei schon, bekommt die neue einen Zusatz „(2)“, „(3)“ … */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <libnsfb.h>
#include <libnsfb_event.h>

#include "utils/errors.h"
#include "utils/log.h"
#include "nsutils/time.h"
#include "netsurf/download.h"
#include "desktop/download.h"

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"

#include "meldung.h"

/* So oft höchstens den Fortschritt zeigen */
#define TAKT_MS 300

const char *ns_download_ordner(void);
bool ns_deutsch(void);

struct gui_download_window {
	struct gui_download_window *naechster;
	struct download_context *ctx;
	FILE *f;
	struct gui_window *gw;
	char pfad[300];
	unsigned long long geschrieben, gesamt;
	uint64_t gemeldet;
	bool fehler;
};

/* laufende Downloads */
static struct gui_download_window *laufende;

static int anzahl_fertig;
/* Z24: zuletzt gezeigter Text (Tests) */
static char letzte_meldung[360];

/* Z24: grösster Download (Endlos-Strom füllte sonst /daten); Tests setzen
 * NS_DOWNLOAD_MAX_TEST */
#define DOWNLOAD_MAX (1024ull * 1024ull * 1024ull)

static unsigned long long download_max(void)
{
	const char *e = getenv("NS_DOWNLOAD_MAX_TEST");
	return e != NULL && e[0] != '\0' ? strtoull(e, NULL, 10) : DOWNLOAD_MAX;
}

const char *ns_download_meldung(void)
{
	return letzte_meldung;
}

#define TEXT(de, en) (ns_deutsch() ? (de) : (en))

extern struct gui_window *window_list;

/* B8-Review: Ist der Tab des Downloads noch offen? (Schliessen gibt sein
 * gui_window frei, der Download läuft weiter) */
static bool lebt(struct gui_window *gw)
{
	for (struct gui_window *g = window_list; g != NULL; g = g->next)
		if (g == gw)
			return true;
	return false;
}

/* `weit` wie bei ns_meldung_download */
static void status(struct gui_download_window *dw, const char *text, int weit)
{
	snprintf(letzte_meldung, sizeof letzte_meldung, "%s", text);
	if (dw->gw != NULL && lebt(dw->gw))
		ns_meldung_download(dw->gw, text, weit);
	NSLOG(netsurf, INFO, "%s", text);
}

/* Dateiname ohne Ordner */
static const char *datei(const struct gui_download_window *dw)
{
	return strrchr(dw->pfad, '/') + 1;
}

static const char *groesse(char *t, size_t n, unsigned long long bytes)
{
	bool mb = bytes >= 10u * 1024u * 1024u;
	snprintf(t, n, "%llu %s", (bytes + 1023) / (mb ? 1024u * 1024u : 1024u), mb ? "MB" : "KB");
	return t;
}

/* Fortschritt: Zahlen zuerst, ein langer Name wird am Ende gekürzt */
static void fortschritt(struct gui_download_window *dw)
{
	char t[340], a[24], b[24];
	nsu_getmonotonic_ms(&dw->gemeldet);
	groesse(a, sizeof a, dw->geschrieben);
	if (dw->gesamt > 0)
		snprintf(t, sizeof t, TEXT("Lädt %s von %s: %s", "Downloading %s of %s: %s"), a, groesse(b, sizeof b, dw->gesamt), datei(dw));
	else
		snprintf(t, sizeof t, TEXT("Lädt %s: %s", "Downloading %s: %s"), a, datei(dw));
	status(dw, t, dw->gesamt > 0 ? (int)(dw->geschrieben * 1000 / dw->gesamt) : -1);
}

/* Dateiname ohne Pfadteile und ohne Zeichen, die FAT nicht mag */
static void name_saeubern(char *ziel, size_t n, const char *name)
{
	size_t k = 0;
	const char *s = strrchr(name, '/');
	s = s != NULL ? s + 1 : name;
	for (; *s && k + 1 < n; s++) {
		unsigned char c = (unsigned char)*s;
		ziel[k++] = (c < 32 || strchr("\\:*?\"<>|", c) != NULL) ? '_' : (char)c;
	}
	ziel[k] = '\0';
	if (k == 0 || strcmp(ziel, ".") == 0 || strcmp(ziel, "..") == 0)
		snprintf(ziel, n, "download");
}

static bool gibt_es(const char *p)
{
	FILE *f = fopen(p, "rb");
	if (f == NULL)
		return false;
	fclose(f);
	return true;
}

static struct gui_download_window *dl_create(struct download_context *ctx, struct gui_window *parent)
{
	const char *ordner = ns_download_ordner();
	struct gui_download_window *dw;
	char name[120], basis[120];
	const char *punkt;
	if (ordner == NULL) {
		ns_meldung_nicht(parent, TEXT("Kein Speicher für Downloads da", "There is no storage for downloads"));
		return NULL;
	}
	dw = calloc(1, sizeof *dw);
	if (dw == NULL)
		return NULL;
	dw->ctx = ctx;
	dw->gw = parent;
	dw->gesamt = download_context_get_total_length(ctx);
	name_saeubern(name, sizeof name, download_context_get_filename(ctx));
	snprintf(dw->pfad, sizeof dw->pfad, "%s/%s", ordner, name);
	/* vorhandene Datei nicht überschreiben: „name (2).ext“ … */
	punkt = strrchr(name, '.');
	snprintf(basis, sizeof basis, "%.*s", punkt != NULL ? (int)(punkt - name) : (int)strlen(name), name);
	for (int i = 2; gibt_es(dw->pfad) && i < 100; i++)
		snprintf(dw->pfad, sizeof dw->pfad, "%s/%s (%d)%s", ordner, basis, i, punkt != NULL ? punkt : "");
	/* B8-Review: auch „(99)“ vorhanden – nichts überschreiben */
	if (gibt_es(dw->pfad)) {
		status(dw, TEXT("In Downloads liegen schon zu viele Dateien mit diesem Namen", "Downloads has too many files with this name"), NS_DL_FEHLER);
		free(dw);
		return NULL;
	}
	dw->f = fopen(dw->pfad, "wb");
	if (dw->f == NULL) {
		char t[340];
		snprintf(t, sizeof t, TEXT("Speichern geht nicht: %s", "Cannot save %s"), datei(dw));
		status(dw, t, NS_DL_FEHLER);
		free(dw);
		return NULL;
	}
	dw->naechster = laufende;
	laufende = dw;
	fortschritt(dw);
	return dw;
}

static void frei(struct gui_download_window *dw)
{
	struct gui_download_window **p = &laufende;
	while (*p != NULL && *p != dw)
		p = &(*p)->naechster;
	if (*p != NULL)
		*p = dw->naechster;
	download_context_destroy(dw->ctx);
	free(dw);
}

/* Browser zu (ns_daten_ende): angefangene Dateien nicht offen und halb
 * liegen lassen */
void ns_downloads_ende(void)
{
	for (struct gui_download_window *dw = laufende; dw != NULL; dw = dw->naechster) {
		if (dw->f != NULL) {
			fclose(dw->f);
			dw->f = NULL;
			remove(dw->pfad);
		}
		dw->fehler = true;
	}
}

/* Z24: Download beenden (halbe Datei weg); NetSurf bricht den Abruf nach
 * NSERROR_SAVE_FAILED ab */
static nserror abbrechen(struct gui_download_window *dw, const char *text)
{
	dw->fehler = true;
	if (dw->f != NULL) {
		fclose(dw->f);
		dw->f = NULL;
		remove(dw->pfad);
	}
	status(dw, text, NS_DL_FEHLER);
	return NSERROR_SAVE_FAILED;
}

static nserror dl_data(struct gui_download_window *dw, const char *data, unsigned int size)
{
	uint64_t jetzt;
	if (dw->fehler)
		return NSERROR_SAVE_FAILED;
	/* Z24: Tab geschlossen – sonst gab es keinen Weg, den Download zu
	 * beenden (nur das Ende des Browsers) */
	if (dw->gw != NULL && !lebt(dw->gw))
		return abbrechen(dw, TEXT("Download abgebrochen (Tab geschlossen)", "Download stopped (tab closed)"));
	if (dw->geschrieben + size > download_max()) {
		char t[120];
		snprintf(t, sizeof t, TEXT("Download abgebrochen: zu gross (über %llu MB)", "Download stopped: too large (over %llu MB)"),
			 download_max() / (1024ull * 1024ull));
		return abbrechen(dw, t);
	}
	if (fwrite(data, 1, size, dw->f) != size) {
		/* NetSurf bricht den Abruf ab: halbe Datei gleich weg */
		return abbrechen(dw, TEXT("Download abgebrochen: Speichern geht nicht. Ist der Speicher voll?",
					  "Download stopped: cannot save. Is the storage full?"));
	}
	dw->geschrieben += size;
	nsu_getmonotonic_ms(&jetzt);
	if (jetzt - dw->gemeldet >= TAKT_MS)
		fortschritt(dw);
	return NSERROR_OK;
}

/* nach einem Fehler kommt kein „done“ mehr: hier aufräumen */
static void dl_error(struct gui_download_window *dw, const char *error_msg)
{
	char t[200];
	if (dw->f != NULL) {
		fclose(dw->f);
		remove(dw->pfad);
	}
	snprintf(t, sizeof t, TEXT("Download fehlgeschlagen: %s", "Download failed: %s"),
		 error_msg != NULL ? error_msg : "");
	/* Z24: nach eigenem Abbruch dessen Grund stehen lassen */
	if (!dw->fehler)
		status(dw, t, NS_DL_FEHLER);
	frei(dw);
}

static void dl_done(struct gui_download_window *dw)
{
	char t[360], g[24];
	/* B8-Review: kürzer als angekündigt (z. B. Zwischenspeicher ohne
	 * Speicher abgebrochen) gilt als fehlgeschlagen */
	bool ok = dw->f != NULL && !dw->fehler && (dw->gesamt == 0 || dw->geschrieben >= dw->gesamt);
	if (dw->f != NULL && fclose(dw->f) != 0)
		ok = false;
	dw->f = NULL;
	if (ok) {
		anzahl_fertig++;
		snprintf(t, sizeof t, TEXT("In Downloads gespeichert: %s (%s)", "Saved to Downloads: %s (%s)"), datei(dw),
			 groesse(g, sizeof g, dw->geschrieben));
	} else {
		/* halbe Datei nicht liegen lassen (nach eigenem Abbruch schon
		 * weg – ein neuer Download gleichen Namens bleibt) */
		if (!dw->fehler)
			remove(dw->pfad);
		snprintf(t, sizeof t, TEXT("Download abgebrochen: Die Verbindung brach ab", "Download stopped: the connection was lost"));
	}
	/* Z24: llcache meldet nach einem Schreibfehler doch noch „fertig“ –
	 * den Grund (z. B. Speicher voll) nicht durch „abgebrochen“ ersetzen */
	if (!dw->fehler)
		status(dw, t, ok ? NS_DL_FERTIG : NS_DL_FEHLER);
	frei(dw);
}

struct gui_download_table ns_download_tabelle = {
	.create = dl_create,
	.data = dl_data,
	.error = dl_error,
	.done = dl_done,
};

/* für Tests: fertige Downloads seit dem Start */
int ns_downloads_fertig(void)
{
	return anzahl_fertig;
}
