/* ESP32-OS, Q2.4 (Nutzer 28.11.): Der Browser zeigt immer, was gerade
 * passiert – nie nur eine weisse Seite. Eine schmale Leiste oben über der
 * Seite (nur sichtbar, solange es etwas zu sagen gibt), ruhig und kurz, auf
 * Deutsch:
 *   - lädt: „Lädt …  123 KB“ (Punkte laufen, geladene Menge wächst),
 *   - Seite zu gross: „Seite zu gross – nur die ersten 512 KB gezeigt“ (die
 *     Grenze, am Board 512 KB), Verbindung mittendrin weg,
 *   - JavaScript-Speicher voll bzw. Seite erschien nicht: „… ohne
 *     JavaScript angezeigt“,
 *   - Fehler beim Laden: keine Verbindung, Zeitüberschreitung, Zertifikat,
 *   - Downloads (c/download.c) und kurze Antworten auf einen Tipp.
 * Hinweise nach dem Laden bleiben HINWEIS_MS stehen, Fehler bis zum
 * nächsten Laden. Ein laufender Download steht so lange da, wie sonst nichts
 * zu melden ist. Die gui.c-Kopie ruft anlegen/lage/laden/weg je Fenster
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
#include "css/utils.h"
#include "html/box.h"
#include "html/box_inspect.h"
#include "html/private.h"

#include <libnsfb.h>
#include <libnsfb_event.h>

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "framebuffer/schedule.h"

#include "aussehen.h"
#include "meldung.h"

/* Höhe der Leiste (Schrift 13 px + Rand); ein Vielfaches von 4, damit die
 * Seite darunter bei jedem Massstab auf ganzen Punkten rollt (c/rolle.h) */
#define HOEHE 24
/* Hinweise (abgeschnitten, ohne JavaScript) so lange zeigen */
#define HINWEIS_MS 5000
/* Lädt-Anzeige so oft auffrischen */
#define TAKT_MS 300
/* So lange nach dem Laden darf ein Skript die Seite noch füllen */
#define LEER_MS 3000

enum art { LADEN, HINWEIS, FEHLER, FERTIG };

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
	/* Was dasteht, wenn sonst nichts zu melden ist: ein laufender Download
	 * oder ein Fehler */
	char ruhe[160];
	enum art ruhe_art;
	int ruhe_weit; /* Fortschritt (0–1000), -1 = unbekannt */
	bool kurz;     /* ein kurzer Hinweis steht darüber */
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
#ifndef ESP_PLATFORM
/* für Tests: alle gezeigten Texte, einer je Zeile */
static char verlauf[8192];
const char *ns_meldung_verlauf(void)
{
	return verlauf;
}
#endif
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

bool ns_rolle_laeuft(struct gui_window *gw); /* c/rolle.h */
void ns_tabs_ueber_seite(void); /* c/tabs.c */
static void verbergen(struct leiste *l);

static void verbergen_spaeter(void *p)
{
	verbergen(finden(p));
}

static void verbergen(struct leiste *l)
{
	if (l == NULL || l->w == NULL)
		return;
	/* Die Seite rückt dann nach: nicht mitten im Rollen, sonst bliebe sie
	 * stehen */
	if (ns_rolle_laeuft(l->gw)) {
		framebuffer_schedule(100, verbergen_spaeter, l->gw);
		return;
	}
	fbtk_destroy_widget(l->w);
	l->w = NULL;
	l->sichtbar = -1;
	l->text[0] = 0;
	/* die Seite unter der Leiste wieder zeichnen */
	fbtk_request_redraw(l->fenster);
}

static void ruhe(struct leiste *l);
static void leer_pruefen(void *p);
static void hinweis_weg(void *p);

/* Tipp auf die Leiste: Hinweise und Fehler verschwinden, der Stand eines
 * Ladens bleibt (danach, das Feld gehört noch zum laufenden Tipp) */
static void weggetippt(void *p)
{
	struct leiste *l = finden(p);
	if (l == NULL || (l->laedt && !l->kurz))
		return;
	framebuffer_schedule(-1, hinweis_weg, l->gw);
	if (l->ruhe_art != LADEN)
		l->ruhe[0] = '\0';
	hinweis_weg(p);
}

static int leiste_klick(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	(void)w;
	if (cbi->event->type == NSFB_EVENT_KEY_UP)
		framebuffer_schedule(0, weggetippt, cbi->context);
	return 1;
}

static void zeigen_weit(struct leiste *l, const char *text, enum art a, int weit)
{
	if (l == NULL || l->fenster == NULL)
		return;
	framebuffer_schedule(-1, verbergen_spaeter, l->gw);
	if (l->w != NULL && l->sichtbar != (int)a) {
		fbtk_destroy_widget(l->w);
		l->w = NULL;
	}
	if (l->w == NULL) {
		static const unsigned zustand[] = { 0, NS_ZU_HINWEIS, NS_ZU_FEHLER, NS_ZU_FERTIG };
		l->w = ns_knopf_anlegen(l->fenster, 0, l->y, l->breite, HOEHE, NS_ART_MELDUNG, NS_Z_KEINS, text, zustand[a], leiste_klick, l->gw,
					NULL);
		if (l->w == NULL)
			return;
		l->sichtbar = (int)a;
		l->text[0] = 0;
	}
	if (strcmp(l->text, text) != 0) {
		/* beim Laden wandert unten ein Strich (Länge unbekannt) */
		int t0 = a == LADEN ? (int)(l->takt * 90 % 1200) - 200 : -1, t1 = 200;
		if (weit >= 0) {
			t0 = 0;
			t1 = weit;
		} else if (t0 < 0) {
			t1 += t0;
			t0 = a == LADEN ? 0 : -1;
		}
		snprintf(l->text, sizeof l->text, "%s", text);
		snprintf(letzter_text, sizeof letzter_text, "%s", text);
#ifndef ESP_PLATFORM
		{
			size_t n = strlen(verlauf);
			snprintf(verlauf + n, sizeof verlauf - n, "%s\n", text);
		}
#endif
		ns_knopf_text(l->w, l->text, t0, t1);
		ns_tabs_ueber_seite();
	}
}

static void zeigen(struct leiste *l, const char *text, enum art a)
{
	zeigen_weit(l, text, a, -1);
}

/* Sonst ist nichts zu melden */
static void ruhe(struct leiste *l)
{
	if (l->kurz)
		return;
	if (l->ruhe[0] != '\0')
		zeigen_weit(l, l->ruhe, l->ruhe_art, l->ruhe_weit);
	else
		verbergen(l);
}

static void hinweis_weg(void *p)
{
	struct leiste *l = finden(p);
	if (l == NULL)
		return;
	l->kurz = false;
	/* (beim Laden zeichnet gleich laden_takt) */
	if (!l->laedt)
		ruhe(l);
}

/* Hinweis für `ms`; danach steht wieder da, was vorher galt */
static void hinweis(struct leiste *l, const char *text, enum art a, int ms)
{
	l->kurz = true;
	zeigen(l, text, a);
	framebuffer_schedule(-1, hinweis_weg, l->gw);
	framebuffer_schedule(ms, hinweis_weg, l->gw);
}

void ns_programm_laedt(void); /* netsurf/src/lib.rs */
static void laden_takt(void *p)
{
	static const char *const punkte[] = { ".  ", ".. ", "..." };
	struct leiste *l = finden(p);
	char t[64];
	if (l == NULL || !l->laedt)
		return;
	l->takt++;
	ns_programm_laedt();
	framebuffer_schedule(TAKT_MS, laden_takt, p);
	if (l->kurz)
		return;
	if (l->geladen >= 1024)
		snprintf(t, sizeof t, TEXT("Lädt %s  %u KB", "Loading %s  %u KB"), punkte[l->takt % 3], (unsigned)(l->geladen / 1024));
	else
		snprintf(t, sizeof t, TEXT("Lädt %s", "Loading %s"), punkte[l->takt % 3]);
	zeigen(l, t, LADEN);
}

/* Kurze Antwort auf einen Tipp (z. B. „Text kopiert“) */
void ns_meldung_kurz(struct gui_window *gw, const char *text)
{
	struct leiste *l = finden(gw);
	if (l != NULL)
		hinweis(l, text, FERTIG, 2000);
}

/* … darauf, dass etwas nicht geht */
void ns_meldung_nicht(struct gui_window *gw, const char *text)
{
	struct leiste *l = finden(gw);
	if (l != NULL)
		hinweis(l, text, HINWEIS, 3000);
}

/* browser_window.c-Kopie: ein Verweis wie mailto: oder tel: */
void ns_meldung_fremder_verweis(struct gui_window *gw)
{
	ns_meldung_nicht(gw, TEXT("Dieser Link lässt sich hier nicht öffnen", "This link cannot be opened here"));
}

/* formular.c: Abschicken mit leerem Pflichtfeld */
void ns_meldung_pflichtfeld(struct gui_window *gw)
{
	ns_meldung_nicht(gw, TEXT("Bitte zuerst die Pflichtfelder ausfüllen", "Please fill in the required fields first"));
}

/* spaet.c: Neben dem JavaScript der Seite hat kein Bild mehr Platz */
void ns_meldung_bilder_fehlen(struct gui_window *gw)
{
	struct leiste *l = finden(gw);
	if (l != NULL)
		hinweis(l, TEXT("Speicher voll, Bilder fehlen. Im Menü hilft „Ohne JavaScript laden“", "Memory full, pictures are missing. Try “Load without JavaScript” in the menu"),
			HINWEIS, HINWEIS_MS);
}

/* Stand eines Downloads: `weit` = Fortschritt (0–1000, -1 = unbekannt),
 * NS_DL_FERTIG oder NS_DL_FEHLER */
void ns_meldung_download(struct gui_window *gw, const char *text, int weit)
{
	struct leiste *l = finden(gw);
	if (l == NULL)
		return;
	if (weit == NS_DL_FERTIG) {
		l->ruhe[0] = '\0';
		hinweis(l, text, FERTIG, HINWEIS_MS);
		return;
	}
	snprintf(l->ruhe, sizeof l->ruhe, "%s", text);
	l->ruhe_art = weit == NS_DL_FEHLER ? FEHLER : LADEN;
	l->ruhe_weit = weit == NS_DL_FEHLER ? -1 : weit;
	if (!l->laedt)
		ruhe(l);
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
	framebuffer_schedule(-1, verbergen_spaeter, gw);
	framebuffer_schedule(-1, weggetippt, gw);
	framebuffer_schedule(-1, leer_pruefen, gw);
	/* die Felder gehören zum Fenster und gehen mit ihm */
	memset(l, 0, sizeof *l);
}

void ns_daten_zwischenspeichern(void); /* c/lesezeichen.c */

/* Das Schreiben hält am Board 0,6 s auf: erst eine Weile nach dem Laden, und
 * nicht, solange etwas lädt oder die Seite rollt */
#ifndef SICHERN_NACH_MS
#define SICHERN_NACH_MS 5000
#endif
static void sichern(void *p)
{
	for (int i = 0; i < MAX_FENSTER; i++)
		if (leisten[i].gw != NULL && (leisten[i].laedt || ns_rolle_laeuft(leisten[i].gw))) {
			framebuffer_schedule(1500, sichern, p);
			return;
		}
	ns_daten_zwischenspeichern();
}

/* Zeigt der Kasten `b` selbst etwas? Fast weisse Flächen zählen nicht, der
 * Grund der ganzen Seite in keiner Farbe (archive.org: #fbfbfd), Bilder dahinter
 * auch nicht (Wartezeichen, das hier stillsteht oder fehlt). */
static bool zu_sehen(struct box *b)
{
	css_color f;
	int x, y;
	if (b->style == NULL || css_computed_visibility(b->style) != CSS_VISIBILITY_VISIBLE)
		return false;
	box_coords(b, &x, &y);
	if (b->width <= 0 || b->height <= 0 || x + b->width <= 0 || y + b->height <= 0)
		return false;
	return b->object != NULL || b->iframe != NULL || b->gadget != NULL || (b->text != NULL && b->length > 0) ||
	       (b->parent != NULL && b->parent->parent != NULL &&
		css_computed_background_color(b->style, &f) == CSS_BACKGROUND_COLOR_COLOR && f >> 24 != 0 && (f & 0xf0f0f0) != 0xf0f0f0);
}

/* Seiten, die erst ihr JavaScript zeichnet, blieben ohne ein Wort weiss
 * (migros.ch, sbb.ch). Füllt sich die Seite später doch, geht die Meldung. */
static void leer_pruefen(void *p)
{
	struct leiste *l = finden(p);
	struct hlcache_handle *h = l != NULL && !l->laedt && !l->fehler ? l->gw->bw->current_content : NULL;
	struct box *b, *n;
	if (h == NULL || content_get_type(h) != CONTENT_HTML || strncmp(nsurl_access(hlcache_handle_get_url(h)), "http", 4) != 0)
		return;
	for (b = ((html_content *)hlcache_handle_get_content(h))->layout; b != NULL && !zu_sehen(b); b = n) {
		n = b->children;
		while (n == NULL && b != NULL) {
			n = b->next;
			b = b->parent;
		}
	}
	if (b == NULL && l->ruhe[0] == '\0') {
		snprintf(l->ruhe, sizeof l->ruhe, "%s",
			 TEXT("Diese Website zeigt hier nichts an. Versuche es am Handy oder Computer.", "This website shows nothing on this device. Try it on a phone or computer."));
		l->ruhe_art = HINWEIS;
		l->ruhe_weit = -1;
	} else if (b != NULL && l->ruhe_art == HINWEIS) {
		l->ruhe[0] = '\0';
	}
	ruhe(l);
	if (b == NULL)
		framebuffer_schedule(LEER_MS, leer_pruefen, p);
}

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
			/* (K283: Name und Passwort zu verlangen, ist kein Fehler) */
			if (u != NULL && strncmp(nsurl_access(u), "about:", 6) == 0 &&
			    strcmp(nsurl_access(u), "about:query/auth") != 0) {
				/* Fehlerseite: die rote Leiste bleibt stehen */
				l->laedt = false;
				return;
			}
		}
		/* neues Laden: Fehler und Zähler zurück; gemerkte Gründe bleiben
		 * (das Neuladen ohne JavaScript beginnt nach dem Merken) */
		l->laedt = true;
		l->fehler = false;
		l->kurz = false;
		if (l->ruhe_art != LADEN)
			l->ruhe[0] = '\0';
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
	/* Z24: Verlauf und Cookies zwischendurch sichern (höchstens jede
	 * Minute, und nicht gerade jetzt) */
	framebuffer_schedule(-1, sichern, NULL);
	framebuffer_schedule(SICHERN_NACH_MS, sichern, NULL);
	/* der Griff kann nach dem Ende freigegeben werden; ein neuer an
	 * derselben Adresse ist ein neues Laden */
	l->inhalt = NULL;
	framebuffer_schedule(-1, laden_takt, gw);
	framebuffer_schedule(LEER_MS, leer_pruefen, gw);
	if (l->fehler)
		return;
	if (l->gemerkt & NS_MELDUNG_LEER) {
		snprintf(l->ruhe, sizeof l->ruhe, TEXT("Leere Antwort vom Server (%u)", "Empty response from the server (%u)"), l->grenze_kb);
		l->ruhe_art = FEHLER;
		l->ruhe_weit = -1;
		l->gemerkt = 0;
		ruhe(l);
		return;
	}
	if ((l->gemerkt & OHNE_JS) && l->starts_seit_ohne_js == 0 && !(l->gemerkt & NS_MELDUNG_ABGESCHNITTEN)) {
		/* erstes Laden endet, das Neuladen ohne JavaScript kommt erst */
		ruhe(l);
		return;
	}
	if ((l->gemerkt & NS_MELDUNG_OHNE_JS_SPEICHER) && l->starts_seit_ohne_js > 0) {
		zeigen(l, TEXT("JavaScript-Speicher voll – Seite ohne JavaScript angezeigt", "JavaScript memory full – page shown without JavaScript"), HINWEIS);
	} else if ((l->gemerkt & NS_MELDUNG_OHNE_JS_LANGSAM) && l->starts_seit_ohne_js > 0) {
		zeigen(l, TEXT("Seite erschien nicht – ohne JavaScript angezeigt", "Page did not appear – shown without JavaScript"), HINWEIS);
	} else if (l->gemerkt & NS_MELDUNG_ABGESCHNITTEN) {
		char t[80];
		snprintf(t, sizeof t,
			 l->grenze_kb == 0 ? TEXT("Verbindung abgebrochen – das Ende der Seite fehlt", "Connection lost – the end of the page is missing")
			 : l->grenze_kb == NS_MELDUNG_ANFANG / 1024 ? TEXT("Seite zu gross – nur der Anfang gezeigt", "Page too large – showing only the beginning")
					   : TEXT("Seite zu gross – nur die ersten %u KB gezeigt", "Page too large – showing only the first %u KB"),
			 l->grenze_kb);
		zeigen(l, t, HINWEIS);
	} else {
		ruhe(l);
		return;
	}
	l->kurz = true;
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

/* Das Neuladen ohne JavaScript entfällt (c/ohne_js.c) */
void ns_meldung_ohne_js_weg(void)
{
	for (int i = 0; i < MAX_FENSTER; i++)
		leisten[i].gemerkt &= ~(unsigned)OHNE_JS;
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

void ns_meldung_leer(nsurl *u, long status)
{
	for (int i = 0; i < MAX_FENSTER; i++) {
		struct leiste *l = &leisten[i];
		struct hlcache_handle *h = l->gw != NULL && l->laedt ? l->gw->bw->loading_content : NULL;
		if (h != NULL && nsurl_compare(hlcache_handle_get_url(h), u, NSURL_COMPLETE)) {
			l->gemerkt |= NS_MELDUNG_LEER;
			l->grenze_kb = (unsigned)status;
		}
	}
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
	if (code == NSERROR_BAD_REDIRECT)
		return TEXT("Fehler beim Laden: Die Seite leitet endlos weiter", "Error loading: the page keeps redirecting");
	if (code == NSERROR_BAD_CERTS || strstr(t, "TLS") != NULL || strstr(t, "Zertifikat") != NULL || strstr(t, "certificate") != NULL)
		return TEXT("Fehler beim Laden: Zertifikat ungültig", "Error loading: certificate invalid");
	if (strstr(t, "Kein WLAN") != NULL || strstr(t, "No Wi-Fi") != NULL)
		return TEXT("Fehler beim Laden: kein WLAN", "Error loading: no Wi-Fi");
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
	/* (bleibt bis zum nächsten Laden, auch nach einem kurzen Hinweis) */
	snprintf(l->ruhe, sizeof l->ruhe, "%s", text);
	l->ruhe_art = FEHLER;
	l->ruhe_weit = -1;
	l->kurz = false;
	framebuffer_schedule(-1, hinweis_weg, l->gw);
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
	ns_tabs_ueber_seite();
}

/* gui.c-Kopie (Verschieben beim Rollen): Höhe der sichtbaren Leiste – der
 * Streifen darunter wird nicht mitkopiert (sonst stünde beim Rollen nach
 * oben eine Kopie der Leiste in der Seite) */
int ns_meldung_hoehe_bw(struct browser_window *bw)
{
	struct leiste *l = bw != NULL ? finden(bw->window) : NULL;
	return l != NULL && l->w != NULL ? HOEHE : 0;
}
