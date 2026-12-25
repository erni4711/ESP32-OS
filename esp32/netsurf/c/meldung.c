/* ESP32-OS, Q2.4 (Nutzer 28.11.): Der Browser zeigt immer, was gerade
 * passiert – nie nur eine weisse Seite. Eine schmale Leiste oben über der
 * Seite (nur sichtbar, solange es etwas zu sagen gibt), ruhig und kurz, auf
 * Deutsch:
 *   - lädt: „Lädt …  123 KB“ (Punkte laufen, geladene Menge wächst),
 *   - Seite zu gross: „Seite zu gross – nach 512 KB abgeschnitten“ (die
 *     Grenze, am Board 512 KB),
 *   - JavaScript-Speicher voll bzw. Seite erschien nicht: „… ohne
 *     JavaScript angezeigt“,
 *   - Fehler beim Laden: keine Verbindung, Zeitüberschreitung, Zertifikat.
 * Hinweise nach dem Laden bleiben HINWEIS_MS stehen, Fehler bis zum
 * nächsten Laden. Die gui.c-Kopie ruft anlegen/lage/laden/weg je Fenster
 * (Tab); abruf.c, ohne_js.c und browser_window.c melden die Gründe. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "utils/errors.h"
#include "utils/nsurl.h"
#include "netsurf/browser_window.h"
#include "netsurf/content.h"
#include "content/content.h"
#include "content/hlcache.h"
#include "desktop/browser_private.h"

#include <libnsfb.h>
#include <libnsfb_event.h>

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "framebuffer/schedule.h"

#include "aussehen.h"
#include "meldung.h"

/* Höhe der Leiste (Schrift 13 px + Rand) */
#define HOEHE 22
/* Hinweise (abgeschnitten, ohne JavaScript) so lange zeigen */
#define HINWEIS_MS 8000
/* Lädt-Anzeige so oft auffrischen */
#define TAKT_MS 300

enum art { LADEN, HINWEIS, FEHLER };

#define MAX_FENSTER 16

/* Das Textfeld der Leiste gibt es nur, solange sie sichtbar ist: angelegt
 * beim Zeigen (liegt dann oben), entfernt beim Verbergen. Unsichtbare
 * Felder im Fenster liessen am Board die Seite weiss (Lauf 29.11.: Seite
 * geladen und antippbar, aber nicht gezeichnet); fbtk ändert die
 * Grundfarbe eines Felds ausserdem nicht nachträglich. */
struct leiste {
	struct gui_window *gw;
	fbtk_widget_t *fenster; /* Fenster des Tabs (Eltern des Felds) */
	int y, breite;          /* Lage unter der Werkzeugleiste */
	fbtk_widget_t *w;       /* Feld, nur solange sichtbar */
	int sichtbar;           /* Art des gezeigten Felds, -1 = keines */
	bool laedt;
	bool fehler;   /* Fehler steht bis zum nächsten Laden */
	/* nach einem Fehler lädt NetSurf seine Fehlerseite (about:query/…):
	 * dieses Laden behält die Fehlermeldung */
	bool fehlerseite_folgt;
	/* Inhalt, den das Hauptfenster beim letzten Ladebeginn lud: NetSurf
	 * meldet auch Ladebeginne von Iframes an das Hauptfenster; nur ein
	 * neuer Inhalt des Hauptfensters ist ein neues Laden (Review Q2) */
	const void *inhalt;
	/* Gründe aus dem Abruf, Grenze, Ladebeginne seit „ohne JS“, geladene
	 * Bytes: je Tab (Review Q2, Befund 5 – vorher für alle Tabs gemeinsam) */
	unsigned gemerkt, grenze_kb, starts_seit_ohne_js;
	uint32_t geladen;
	unsigned takt; /* Punkte der Lädt-Anzeige */
	char text[160];
};

static struct leiste leisten[MAX_FENSTER];

/* Gründe aus dem Abruf (nicht an ein Fenster gebunden: gilt für das nächste
 * Ende eines Ladens) */
/* Grenze, an der die Seite abgeschnitten wurde (KB, am Board 512) */
/* Ladebeginne seit dem Merken von „ohne JavaScript“: der Hinweis gehört
 * an das Ende des Neuladens, nicht an das Ende des ersten Ladens (sonst
 * stünde er nur kurz da und „Lädt …“ des Neuladens überdeckte ihn) */
#define OHNE_JS (NS_MELDUNG_OHNE_JS_SPEICHER | NS_MELDUNG_OHNE_JS_LANGSAM)
/* Geladene Bytes seit dem Beginn des letzten Ladens (alle Abrufe) */
/* für Tests: zuletzt gezeigter Text (auch nach dem Ausblenden) */
static char letzter_text[160];
/* für Tests: letzter Grund eines Fehlers (Detailzeile der Fehlerseite) */
static char letzter_grund[256];

/* Sprache der Texte wie der Knopf „Ohne JS“ (ohne_js.c): Deutsch bei
 * LANGUAGE=de…, sonst Englisch */
bool ns_deutsch(void)
{
	const char *s = getenv("LANGUAGE");
	return s != NULL && strncmp(s, "de", 2) == 0;
}
#define TEXT(de, en) (ns_deutsch() ? (de) : (en))

static struct leiste *finden(struct gui_window *gw)
{
	if (gw == NULL)
		return NULL;
	for (int i = 0; i < MAX_FENSTER; i++)
		if (leisten[i].gw == gw)
			return &leisten[i];
	return NULL;
}

static void verbergen(struct leiste *l)
{
	if (l == NULL || l->w == NULL)
		return;
	fbtk_destroy_widget(l->w);
	l->w = NULL;
	l->sichtbar = -1;
	l->text[0] = 0;
	/* die Seite unter der Leiste wieder zeichnen */
	fbtk_request_redraw(l->fenster);
}

static void zeigen(struct leiste *l, const char *text, enum art a)
{
	if (l == NULL || l->fenster == NULL)
		return;
	if (l->w != NULL && l->sichtbar != (int)a) {
		fbtk_destroy_widget(l->w);
		l->w = NULL;
	}
	if (l->w == NULL) {
		static const unsigned zustand[] = { 0, NS_ZU_HINWEIS, NS_ZU_FEHLER };
		l->w = ns_knopf_anlegen(l->fenster, 0, l->y, l->breite, HOEHE, NS_ART_MELDUNG, NS_Z_KEINS, text, zustand[a], NULL, NULL,
					NULL);
		if (l->w == NULL)
			return;
		l->sichtbar = (int)a;
		l->text[0] = 0;
	}
	if (strcmp(l->text, text) != 0) {
		/* beim Laden wandert unten ein Strich (Länge unbekannt) */
		int t0 = a == LADEN ? (int)(l->takt * 90 % 1200) - 200 : -1;
		snprintf(l->text, sizeof l->text, "%s", text);
		snprintf(letzter_text, sizeof letzter_text, "%s", text);
		ns_knopf_text(l->w, l->text, t0 < 0 && a == LADEN ? 0 : t0, t0 < 0 ? 200 + t0 : 200);
	}
}

static void hinweis_weg(void *p)
{
	struct leiste *l = finden(p);
	if (l != NULL && !l->laedt && !l->fehler)
		verbergen(l);
}

static void laden_takt(void *p)
{
	static const char *const punkte[] = { ".  ", ".. ", "..." };
	struct leiste *l = finden(p);
	char t[64];
	if (l == NULL || !l->laedt)
		return;
	l->takt++;
	if (l->geladen >= 1024)
		snprintf(t, sizeof t, TEXT("Lädt %s  %u KB", "Loading %s  %u KB"), punkte[l->takt % 3], (unsigned)(l->geladen / 1024));
	else
		snprintf(t, sizeof t, TEXT("Lädt %s", "Loading %s"), punkte[l->takt % 3]);
	zeigen(l, t, LADEN);
	framebuffer_schedule(TAKT_MS, laden_takt, p);
}

/* Kurzer Hinweis (z. B. „Text kopiert“), wenn sonst nichts zu melden ist */
void ns_meldung_kurz(struct gui_window *gw, const char *text)
{
	struct leiste *l = finden(gw);
	if (l == NULL || l->laedt || l->fehler)
		return;
	zeigen(l, text, HINWEIS);
	framebuffer_schedule(-1, hinweis_weg, gw);
	framebuffer_schedule(2000, hinweis_weg, gw);
}

void ns_meldung_anlegen(struct gui_window *gw, fbtk_widget_t *fenster, int y, int breite)
{
	for (int i = 0; i < MAX_FENSTER; i++) {
		if (leisten[i].gw != NULL)
			continue;
		memset(&leisten[i], 0, sizeof leisten[i]);
		leisten[i].gw = gw;
		leisten[i].fenster = fenster;
		leisten[i].y = y;
		leisten[i].breite = breite;
		leisten[i].sichtbar = -1;
		return;
	}
}

void ns_meldung_lage(struct gui_window *gw, int y, int breite)
{
	struct leiste *l = finden(gw);
	if (l == NULL)
		return;
	l->y = y;
	l->breite = breite;
	if (l->w != NULL)
		fbtk_set_pos_and_size(l->w, 0, y, breite, HOEHE);
}

void ns_meldung_weg(struct gui_window *gw)
{
	struct leiste *l = finden(gw);
	if (l == NULL)
		return;
	framebuffer_schedule(-1, laden_takt, gw);
	framebuffer_schedule(-1, hinweis_weg, gw);
	/* die Felder gehören zum Fenster und gehen mit ihm */
	memset(l, 0, sizeof *l);
}

void ns_daten_zwischenspeichern(void); /* c/lesezeichen.c */

void ns_meldung_laden(struct gui_window *gw, struct browser_window *bw, bool an)
{
	struct leiste *l = finden(gw);
	if (l == NULL)
		return;
	if (an) {
		struct hlcache_handle *h = bw != NULL ? bw->loading_content : NULL;
		const void *c = h;
		if (c == NULL || c == l->inhalt) {
			/* Iframe o. ä.: gehört zum laufenden oder fertigen Laden */
			return;
		}
		l->inhalt = c;
		if (l->fehlerseite_folgt) {
			/* Fehlerseiten von NetSurf sind about:query/…; kam keine
			 * (Review Q2), ist das ein gewöhnliches neues Laden */
			nsurl *u = hlcache_handle_get_url(h);
			l->fehlerseite_folgt = false;
			if (u != NULL && strncmp(nsurl_access(u), "about:", 6) == 0) {
				/* Fehlerseite: die rote Leiste bleibt stehen */
				l->laedt = false;
				return;
			}
		}
		/* neues Laden: Fehler und Zähler zurück; gemerkte Gründe bleiben
		 * (das Neuladen ohne JavaScript beginnt nach dem Merken) */
		l->laedt = true;
		l->fehler = false;
		l->takt = 0;
		l->geladen = 0;
		if (l->gemerkt & OHNE_JS)
			l->starts_seit_ohne_js++;
		framebuffer_schedule(-1, hinweis_weg, gw);
		framebuffer_schedule(-1, laden_takt, gw);
		laden_takt(gw);
		return;
	}
	if (!l->laedt) {
		/* Ende eines nicht gezählten Ladens (Iframe nach dem Seitenende,
		 * Fehlerseite): Leiste bleibt, wie sie ist */
		return;
	}
	l->laedt = false;
	/* Z24: Verlauf und Cookies zwischendurch sichern (c/lesezeichen.c,
	 * höchstens jede Minute) */
	ns_daten_zwischenspeichern();
	/* der Griff kann nach dem Ende freigegeben werden; ein neuer an
	 * derselben Adresse ist ein neues Laden */
	l->inhalt = NULL;
	framebuffer_schedule(-1, laden_takt, gw);
	if (l->fehler)
		return;
	if ((l->gemerkt & OHNE_JS) && l->starts_seit_ohne_js == 0 && !(l->gemerkt & NS_MELDUNG_ABGESCHNITTEN)) {
		/* erstes Laden endet, das Neuladen ohne JavaScript kommt erst */
		verbergen(l);
		return;
	}
	if ((l->gemerkt & NS_MELDUNG_OHNE_JS_SPEICHER) && l->starts_seit_ohne_js > 0) {
		zeigen(l, TEXT("JavaScript-Speicher voll – Seite ohne JavaScript angezeigt", "JavaScript memory full – page shown without JavaScript"), HINWEIS);
	} else if ((l->gemerkt & NS_MELDUNG_OHNE_JS_LANGSAM) && l->starts_seit_ohne_js > 0) {
		zeigen(l, TEXT("Seite erschien nicht – ohne JavaScript angezeigt", "Page did not appear – shown without JavaScript"), HINWEIS);
	} else if (l->gemerkt & NS_MELDUNG_ABGESCHNITTEN) {
		char t[80];
		snprintf(t, sizeof t, TEXT("Seite zu gross – nach %u KB abgeschnitten", "Page too large – cut off after %u KB"), l->grenze_kb);
		zeigen(l, t, HINWEIS);
	} else {
		verbergen(l);
		return;
	}
	/* gezeigt: Abschneiden immer vergessen, „ohne JS“ nur nach dem Neuladen */
	if (l->starts_seit_ohne_js > 0)
		l->gemerkt = 0;
	else
		l->gemerkt &= ~NS_MELDUNG_ABGESCHNITTEN;
	framebuffer_schedule(HINWEIS_MS, hinweis_weg, gw);
}

/* Gründe ohne Fenster (Abruf, „ohne JS“) gehören zum Tab, der gerade lädt;
 * lädt keiner, zu allen (ein Neuladen ohne JS beginnt erst danach) */
static void fuer_ladende(void (*f)(struct leiste *, size_t), size_t wert)
{
	bool einer = false;
	for (int i = 0; i < MAX_FENSTER; i++)
		if (leisten[i].gw != NULL && leisten[i].laedt) {
			f(&leisten[i], wert);
			einer = true;
		}
	if (!einer)
		for (int i = 0; i < MAX_FENSTER; i++)
			if (leisten[i].gw != NULL)
				f(&leisten[i], wert);
}

static void merken_in(struct leiste *l, size_t grund)
{
	if (grund & OHNE_JS)
		l->starts_seit_ohne_js = 0;
	l->gemerkt |= (unsigned)grund;
}

static void abgeschnitten_in(struct leiste *l, size_t grenze)
{
	l->grenze_kb = (unsigned)((grenze + 1023) / 1024);
	l->gemerkt |= NS_MELDUNG_ABGESCHNITTEN;
}

static void bytes_in(struct leiste *l, size_t n)
{
	l->geladen += (uint32_t)n;
}

void ns_meldung_merken(unsigned grund)
{
	fuer_ladende(merken_in, grund);
}

void ns_meldung_abgeschnitten(size_t grenze)
{
	fuer_ladende(abgeschnitten_in, grenze);
}

void ns_meldung_bytes(size_t n)
{
	fuer_ladende(bytes_in, n);
}

/* Kurzer deutscher Text zu einem Fehler beim Laden: aus dem Fehlercode
 * und dem Text des Abrufs (c/transport_esp.c erklärt die Ursache auf
 * Deutsch, der Code ist dort meist allgemein) */
const char *ns_meldung_fehlertext(nserror code, const char *text)
{
	const char *t = text != NULL ? text : "";
	/* Speicher voll (NetSurf, 20min.ch am Board 05.12.): vorher hiess das
	 * „keine Verbindung“, obwohl das WLAN verbunden war */
	if (code == NSERROR_NOMEM || strstr(t, "Speicher") != NULL || strstr(t, "memory") != NULL)
		return TEXT("Fehler beim Laden: zu wenig Speicher (Seite zu gross)", "Error loading: not enough memory (page too large)");
	if (code == NSERROR_BAD_CERTS || strstr(t, "TLS") != NULL || strstr(t, "Zertifikat") != NULL || strstr(t, "certificate") != NULL)
		return TEXT("Fehler beim Laden: Zertifikat ungültig", "Error loading: certificate invalid");
	/* „nicht gefunden“ vor „antwortet nicht“: der DNS-Text enthält beides */
	if (code == NSERROR_NOT_FOUND || code == NSERROR_BAD_URL || strstr(t, "nicht gefunden") != NULL || strstr(t, "not found") != NULL)
		return TEXT("Fehler beim Laden: Adresse nicht gefunden", "Error loading: address not found");
	if (code == NSERROR_TIMEOUT || strstr(t, "Zeitüberschreitung") != NULL || strstr(t, "antwortet nicht") != NULL ||
	    strstr(t, "Keine Antwort") != NULL || strstr(t, "timeout") != NULL ||
	    strstr(t, "does not answer") != NULL || strstr(t, "No response") != NULL)
		return TEXT("Fehler beim Laden: Zeitüberschreitung", "Error loading: timeout");
	if (strstr(t, "abgebrochen") != NULL || strstr(t, "aborted") != NULL)
		return TEXT("Fehler beim Laden: Verbindung abgebrochen", "Error loading: connection aborted");
	return TEXT("Fehler beim Laden: keine Verbindung", "Error loading: no connection");
}

void ns_meldung_fehler(struct browser_window *bw, nserror code, const char *grund)
{
	struct leiste *l = bw != NULL ? finden(bw->window) : NULL;
	const char *text = ns_meldung_fehlertext(code, grund);
	snprintf(letzter_grund, sizeof letzter_grund, "%s", grund != NULL ? grund : "");
	/* Ursache ins Log: welcher Abruf welches Fensters (20min.ch am Board
	 * 05.12.: Leiste „keine Verbindung“ bei verbundenem WLAN) */
	{
		struct hlcache_handle *h = bw != NULL ? bw->loading_content : NULL;
		nsurl *u = h != NULL ? hlcache_handle_get_url(h) : NULL;
		fprintf(stderr, "ns_meldung: Fehler %d (%.120s) im %s, Adresse %.100s\n", (int)code,
			grund != NULL ? grund : "-", bw != NULL && bw->parent != NULL ? "Unterfenster" : "Hauptfenster",
			u != NULL ? nsurl_access(u) : "-");
	}
	/* Fehler eines Unterfensters (Iframe, z. B. ein vom DNS gesperrter
	 * Werbe- oder Einwilligungsrahmen): die Seite selbst ist geladen, die
	 * Leiste bleibt ruhig (20min.ch: „keine Verbindung“ bei verbundenem
	 * WLAN) */
	if (bw != NULL && bw->parent != NULL)
		return;
	if (l == NULL)
		return;
	l->fehler = true;
	l->fehlerseite_folgt = true;
	l->laedt = false;
	/* der fehlgeschlagene Inhalt ist weg (Adresse wird frei) */
	l->inhalt = NULL;
	framebuffer_schedule(-1, laden_takt, bw->window);
	l->gemerkt = 0;
	zeigen(l, text, FEHLER);
}

const char *ns_meldung_grund(void)
{
	return letzter_grund;
}

const char *ns_meldung_text(void)
{
	return letzter_text;
}

bool ns_meldung_sichtbar(void)
{
	for (int i = 0; i < MAX_FENSTER; i++)
		if (leisten[i].gw != NULL && leisten[i].w != NULL)
			return true;
	return false;
}

/* gui.c-Kopie, nach jedem Zeichnen der Seite: die Leiste liegt als eigenes
 * Feld über der Seite und wird im selben Durchlauf danach neu gezeichnet
 * (sie steht nach dem Browser in der Liste) – die Seite übermalt sie nie
 * sichtbar. */
void ns_meldung_ueber_seite(struct gui_window *gw)
{
	struct leiste *l = finden(gw);
	if (l != NULL && l->w != NULL)
		fbtk_request_redraw(l->w);
}

/* gui.c-Kopie (Verschieben beim Rollen): Höhe der sichtbaren Leiste – der
 * Streifen darunter wird nicht mitkopiert (sonst stünde beim Rollen nach
 * oben eine Kopie der Leiste in der Seite) */
int ns_meldung_hoehe_bw(struct browser_window *bw)
{
	struct leiste *l = bw != NULL ? finden(bw->window) : NULL;
	return l != NULL && l->w != NULL ? HOEHE : 0;
}
