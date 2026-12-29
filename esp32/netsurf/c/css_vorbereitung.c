/* ESP32-OS, Browser (Q3): CSS-Text vorbereiten, bevor libcss ihn liest.
 *
 * libcss 0.9 (NetSurf 3.11) kennt keine eigenen Eigenschaften (`--name`),
 * kein `var()`, kein `calc()`, keine Leerzeichen-Schreibweise von `rgb()` und
 * keine logischen Eigenschaften. Am Board waren das die häufigsten
 * verworfenen Deklarationen der 30 Testseiten (c/css_luecken.c: var() 8677,
 * calc() 1055, rgb() 468, margin-block-start/-inline-start, inline-size …).
 * Diese Datei schreibt den Text so um, dass libcss ihn versteht:
 *
 * 1. Eigene Eigenschaften sammeln (je Seite im Hauptfenster – die Kopie von
 *    desktop/browser_window.c leert die Tabelle –, alle Stylesheets und
 *    style-Attribute). Vorrang hat (enum vorrang) eine Definition in
 *    `:root`/`html`/`body`/`*` auf oberster Ebene, dann dieselben in `@media`
 *    (die spätere gilt, wie in der Kaskade), dann andere Regeln (die erste
 *    gilt: Grundwerte stehen vor Abwandlungen wie :hover oder .aktiv),
 *    zuletzt das Design, das nicht gilt (die erste gilt, jede andere
 *    Definition schlägt sie – Board 26.11.: DuckDuckGo wurde sonst schwarz).
 *    Werte je Element gibt es nicht. Näherung: Zuerst gilt, was in der
 *    Regel selbst steht; was nur an einer Abwandlung steht (`.knopf--rot`),
 *    gilt nicht für den Stamm (`.knopf`), dafür folgt dessen Regel mit den
 *    Werten der Abwandlung noch einmal (abwandeln()).
 *    Im hellen System ist das alles mit „dark“ im Selektor oder in der
 *    @media-Bedingung. Im dunklen gilt `@media (prefers-color-scheme: dark)`
 *    wie die oberste Ebene, und bei Selektoren wie `[data-theme=dark]` oder
 *    `:root:not(.light)` entscheidet, was an <html> und <body> steht
 *    (c/design.c).
 * 2. `var(--name[, ersatz])` durch den Wert ersetzen (verschachtelt bis
 *    Tiefe 8), sonst durch den Ersatz; unbekannt: unverändert (libcss
 *    verwirft die Deklaration wie vorher).
 * 3. `calc(…)` ausrechnen, wenn alle Glieder dieselbe Einheit haben bzw.
 *    Faktoren ohne Einheit sind (`calc(2 * 8px)` → `16px`); `50% - 10px`
 *    als eine Zahl, mit der der Seitenaufbau genau rechnet (rechnet_genau()),
 *    in Rasterspalten genau (spur()), sonst ungefähr als Prozent; andere
 *    gemischte Einheiten bleiben.
 * 4. `rgb(a b c / d)` → `rgba(a,b,c,d)`, `rgb(a b c)` → `rgb(a,b,c)`
 *    (ebenso hsl).
 * 5. Logische Eigenschaften (links nach rechts) auf die physischen:
 *    margin-inline-start → margin-left, inline-size → width …
 * 6. (Y3) `border-radius` und `box-shadow` in Eigenschaften, die libcss
 *    rechnet und NetSurf nicht liest (Mehrspalten/Seitenumbruch, siehe
 *    c/ecken.c; vom Autor gesetzte Werte dieser Eigenschaften entfallen),
 *    `gap` und `display: grid` mit den Spalten aus `grid-template-columns`
 *    ebenso (c/raster.c).
 *    Übergänge (`transition`) kennt NetSurf nicht: ein neuer Zustand
 *    (Klasse, :hover) gilt sofort – das ist der Endzustand.
 * 7. Regeln einebnen (vor 3.–6.): Verschachteltes, `@layer`, `@supports`,
 *    `@container`, `:is()` … (ebnen()).
 *
 * Stylesheets kommen in Teilstücken: verarbeitet wird bis zur letzten
 * vollständigen Regel (`}` ausserhalb von Kommentar und Zeichenkette), der
 * Rest wartet auf das nächste Stück (Puffer je Stylesheet, `schluessel`).
 *
 * Mehrere Stylesheets laden nebeneinander: Kommt das mit den Eigenschaften
 * zuletzt, fehlen sie den anderen. Diese liest der Browser vor dem ersten
 * Seitenaufbau noch einmal (ns_css_nochmal).
 */
#include <ctype.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include <libwapcaplet/libwapcaplet.h>
#include <libcss/libcss.h>
#include "utils/config.h"
#include "aussehen.h"

/* Am Board ist diese Datei auf Grösse übersetzt (komponenten/netsurf); was
 * jedes Zeichen eines Stylesheets ansieht, bleibt schnell. */
#if defined(__riscv) && defined(__OPTIMIZE_SIZE__)
#define SCHNELL __attribute__((optimize("O2")))
#else
#define SCHNELL
#endif

/* c/design.c */
bool ns_wurzel_attribut(bool body, const char *name, size_t n, char *aus, size_t max);

/* ------------------------------------------------------ Textpuffer */

struct puffer {
	char *d;
	size_t n, platz;
	size_t grenze; /* mehr ist ein Fehler (0: ohne) */
	bool fehler;
};

static void p_platz(struct puffer *p, size_t mehr)
{
	size_t neu;
	char *d;
	if (p->fehler || p->n + mehr + 1 <= p->platz)
		return;
	if (p->grenze > 0 && p->n + mehr > p->grenze) {
		p->fehler = true;
		return;
	}
	neu = p->platz ? p->platz : 256;
	while (neu < p->n + mehr + 1)
		neu *= 2;
	d = realloc(p->d, neu);
	if (d == NULL) /* knapp: nur, was es wirklich braucht */
		d = realloc(p->d, neu = p->n + mehr + 1);
	if (d == NULL) {
		p->fehler = true;
		return;
	}
	p->d = d;
	p->platz = neu;
}

static void p_text(struct puffer *p, const char *s, size_t n)
{
	p_platz(p, n);
	if (p->fehler)
		return;
	memcpy(p->d + p->n, s, n);
	p->n += n;
	p->d[p->n] = 0;
}

static inline void p_zeichen(struct puffer *p, char c)
{
	if (p->n + 1 < p->platz && !p->fehler) {
		p->d[p->n++] = c;
		p->d[p->n] = 0;
	} else {
		p_text(p, &c, 1);
	}
}

/* „@“ einer @-Regel, die ebnen() schreibt. In den Texten der Seite kommt das
 * Zeichen nicht vor (saeubern, var_setzen). */
#define UNSER '\1'

/* Fertiger Text aus s[0..n): Nur UNSER wird ein „@“, jedes andere steht als
 * `\40 ` da. Mit malloc; NULL: kein Speicher */
static char *fertig(const char *s, size_t n, size_t *aus_n)
{
	struct puffer p = { 0 };
	size_t i, a = 0;
	for (i = 0; i < n; i++) {
		const bool flucht = s[i] == '\\' && i + 1 < n;
		if (flucht && s[i + 1] != '@') {
			i++;
			continue;
		}
		if (!flucht && s[i] != '@' && s[i] != UNSER)
			continue;
		p_text(&p, s + a, i - a);
		p_text(&p, s[i] == UNSER ? "@" : "\\40 ", s[i] == UNSER ? 1 : 4);
		i += flucht;
		a = i + 1;
	}
	p_text(&p, s + a, n - a);
	if (p.fehler) {
		free(p.d);
		p = (struct puffer){ 0 };
	}
	*aus_n = p.n;
	return p.d;
}

/* Neues Stück in `p` ab `ab`: Zeilen enden mit \n, andere Steuerzeichen und
 * die Nullbytes und die Kennung von UTF-16 fallen weg */
static void saeubern(struct puffer *p, size_t ab)
{
	const bool breit = memchr(p->d + ab, 0, p->n - ab) != NULL;
	size_t i, j = ab;
	for (i = ab; i < p->n; i++) {
		char c = p->d[i];
		if (c == '\f' || (c == '\r' && p->d[i + 1] != '\n'))
			c = '\n';
		if ((unsigned char)c < ' ' ? c == '\t' || c == '\n' : !breit || (unsigned char)c < 0xFE)
			p->d[j++] = c;
	}
	p->d[p->n = j] = 0;
}

/* ------------------------------------------------- Eigenschaften */

#define VAR_PLAETZE 4096 /* Hash-Tabelle, höchstens 3/4 belegt */
#define VAR_MAX_BYTES (384u * 1024u)
#define VAR_NAME_MAX 96
#define VAR_WERT_MAX 512

enum vorrang {
	V_FREMD, /* das andere Design */
	V_REGEL,
	V_REGEL_DESIGN, /* … im Block des geltenden Designs */
	V_WURZEL_MEDIA,
	V_WURZEL,
	V_WURZEL_DESIGN, /* `[data-…]` im Block des geltenden Designs */
	V_WURZEL_STIL, /* `style` von <html> oder <body> */
};

struct variable {
	char *name; /* "--x" */
	char *wert; /* dahinter die Klasse der Regel: "" überall, "?" unklar */
	uint8_t vorrang;
};

static struct variable *vars; /* VAR_PLAETZE Einträge, bei Bedarf */
static size_t vars_anzahl, vars_bytes;
static unsigned vars_ersetzt, vars_unbekannt;

static uint32_t hash(const char *s, size_t n)
{
	uint32_t h = 2166136261u;
	size_t i;
	for (i = 0; i < n; i++)
		h = (h ^ (uint8_t)s[i]) * 16777619u;
	return h;
}

/* Je Stylesheet, was ihm fehlte (Streuwerte der Namen) */
struct luecke {
	struct luecke *naechste;
	const void *schluessel;
	uint32_t seite; /* für diese Seite sind seine Eigenschaften gesammelt */
	uint32_t n, namen[24];
	bool eigen; /* setzt eigene Eigenschaften ein */
};
static struct luecke *luecken, *dabei; /* dabei: das, das gerade gelesen wird */
static struct luecke *nochmal;	       /* … zum zweiten Mal */
static uint32_t seite_nr;
static uint32_t stil_seite, stil_html; /* für diese Seite ist der Stil von <body>, <html> gelesen */
static double rem_px = 16; /* `html { font-size: 62.5% }` */
static bool stil_spaet;	    /* … erst nach dem ersten Stylesheet */

static struct luecke **luecke_von(const void *k)
{
	struct luecke **l = &luecken;
	while (*l != NULL && (*l)->schluessel != k)
		l = &(*l)->naechste;
	return l;
}

/* `fremd`: Es gibt sie, aber nur aus einem Design, das nicht gilt */
#define FREMD 0x80000000u
static void fehlt(const char *name, size_t n, bool fremd)
{
	const uint32_t h = (hash(name, n) & ~FREMD) | (fremd ? FREMD : 0);
	uint32_t i;
	for (i = 0; dabei != NULL && i < dabei->n; i++)
		if (dabei->namen[i] == h)
			return;
	if (dabei != NULL && i < sizeof dabei->namen / sizeof dabei->namen[0])
		dabei->namen[dabei->n++] = h;
}

static struct variable *var_suchen(const char *name, size_t n, bool anlegen)
{
	uint32_t i;
	if (vars == NULL) {
		if (!anlegen)
			return NULL;
		vars = calloc(VAR_PLAETZE, sizeof *vars);
		if (vars == NULL)
			return NULL;
	}
	i = hash(name, n) & (VAR_PLAETZE - 1);
	for (;;) {
		struct variable *v = &vars[i];
		if (v->name == NULL)
			return anlegen && vars_anzahl < VAR_PLAETZE * 3 / 4 ? v : NULL;
		if (strlen(v->name) == n && memcmp(v->name, name, n) == 0)
			return v;
		i = (i + 1) & (VAR_PLAETZE - 1);
	}
}

static char *kopie(const char *s, size_t n)
{
	char *d = malloc(n + 1);
	if (d != NULL) {
		memcpy(d, s, n);
		d[n] = 0;
	}
	return d;
}

/* zwei Texte, jeder mit einer Null am Ende */
static char *kopie2(const char *s, size_t n, const char *t, size_t m)
{
	char *d = malloc(n + m + 2);
	if (d != NULL) {
		memcpy(d, s, n);
		d[n] = 0;
		memcpy(d + n + 1, t, m);
		d[n + 1 + m] = 0;
	}
	return d;
}

static bool namenszeichen(char c);

/* K266: `a { color: var(--link) }`, `.dunkel { --link: white }`: Welche Farbe
 * gilt, hängt davon ab, wo das Element steht (dw.com, theguardian.com: dunkle
 * Schrift auf dunklem Grund). In der Regel steht dafür ein Merker,
 * `rgba(90,h,l,0)`. Wählt libcss den Stil eines Elements (select.c-Kopie), sucht
 * ns_farbe_am_ort den nächsten Vorfahren, der die Eigenschaft setzt.
 * Die Merker bleiben über Seiten hinweg: libcss behält gelesene Stylesheets. */
#define ORT_FARBEN 8192 /* höchstens; wächst zu je 256 (2 KB) */
#define ORT_SETZER 512
#define ORT_MERKER 0x005A0000u

static struct {
	uint32_t name, farbe; /* Streuwert des Namens; Farbe ohne Setzer */
} *ort_farben;
static size_t ort_farben_n;
bool ns_css_ort = true; /* aus: nur für Tests, die den Text vergleichen */

static struct ort_setzer {
	uint32_t name, farbe;
	lwc_string *klasse;
	char *wert;    /* bis zur ersten Frage */
	uint32_t weiter; /* `--a: var(--b)`: Streuwert von --b */
	bool gelesen, gueltig;
	bool tripel;     /* `255, 255, 255` für `rgb(var(--x))` */
} *ort_setzer;
static size_t ort_setzer_n;

static void setzer_leeren(void)
{
	while (ort_setzer_n > 0) {
		ort_setzer_n--;
		lwc_string_unref(ort_setzer[ort_setzer_n].klasse);
		free(ort_setzer[ort_setzer_n].wert);
	}
}

static bool farbe_lesen(const char *s, size_t n, uint32_t *f);

/* `255, 255, 255`, wie es in `rgb(var(--x))` steht */
static bool tripel_lesen(const char *s, size_t n, uint32_t *f)
{
	char t[48];
	size_t i;
	while (n > 0 && isspace((unsigned char)*s)) {
		s++;
		n--;
	}
	if (n < 5 || n > 40)
		return false;
	for (i = 0; i < n; i++)
		if (!isdigit((unsigned char)s[i]) && !isspace((unsigned char)s[i]) && s[i] != ',' && s[i] != '.' && s[i] != '%')
			return false;
	memcpy(t, "rgb(", 4);
	memcpy(t + 4, s, n);
	t[n + 4] = ')';
	return farbe_lesen(t, n + 5, f);
}

/* `--name: wert` in der Regel `sel`: für jede einzelne Klasse darin merken.
 * Bit 0 des Streuwerts ist frei: In ort_farben heisst es „steht in rgb()“ */
static void setzer_merken(const char *name, size_t nn, const char *wert, size_t wn, const char *sel, size_t sn)
{
	const uint32_t h = hash(name, nn) & ~1u;
	uint32_t f;
	size_t i, e, k;
	while (wn > 0 && isspace((unsigned char)*wert)) {
		wert++;
		wn--;
	}
	while (wn > 0 && isspace((unsigned char)wert[wn - 1]))
		wn--;
	if (wn == 0 || wn > 80 || (*wert != '#' && !isalpha((unsigned char)*wert) && !tripel_lesen(wert, wn, &f)))
		return;
	for (i = 0; i < sn; i = e + 1) {
		lwc_string *klasse;
		char *w;
		size_t a = i, b;
		for (e = i; e < sn && sel[e] != ','; e++)
			;
		for (b = e; b > a && isspace((unsigned char)sel[b - 1]); b--)
			;
		while (a < b && isspace((unsigned char)sel[a]))
			a++;
		for (k = a + 1; k < b && namenszeichen(sel[k]); k++)
			;
		if (b - a < 2 || sel[a] != '.' || k != b)
			continue;
		if (ort_setzer == NULL && (ort_setzer = malloc(ORT_SETZER * sizeof *ort_setzer)) == NULL)
			return;
		if (lwc_intern_string(sel + a + 1, b - a - 1, &klasse) != lwc_error_ok)
			return;
		for (k = 0; k < ort_setzer_n && (ort_setzer[k].name != h || ort_setzer[k].klasse != klasse); k++)
			;
		if (k == ORT_SETZER || (w = kopie(wert, wn)) == NULL) {
			lwc_string_unref(klasse);
			return;
		}
		if (k < ort_setzer_n) {
			lwc_string_unref(ort_setzer[k].klasse);
			free(ort_setzer[k].wert);
		} else {
			ort_setzer_n++;
		}
		ort_setzer[k] = (struct ort_setzer){ .name = h, .klasse = klasse, .wert = w };
	}
}

static void var_setzen(const char *name, size_t nn, const char *wert, size_t wn, uint8_t vorrang, const char *wo, size_t wo_n)
{
	struct variable *v;
	char *w;
	while (wn > 0 && isspace((unsigned char)wert[wn - 1]))
		wn--;
	while (wn > 0 && isspace((unsigned char)*wert)) {
		wert++;
		wn--;
	}
	/* „!important“ gehört nicht zum Wert */
	if (wn >= 10 && strncmp(wert + wn - 10, "!important", 10) == 0) {
		wn -= 10;
		while (wn > 0 && isspace((unsigned char)wert[wn - 1]))
			wn--;
	}
	if (nn < 3 || nn > VAR_NAME_MAX || wn > VAR_WERT_MAX || memchr(wert, UNSER, wn) != NULL)
		return;
	v = var_suchen(name, nn, true);
	if (v == NULL)
		return;
	if (v->name != NULL) {
		if (vorrang < v->vorrang)
			return;
		/* andere Regeln und dunkles Design: die erste Definition gilt */
		if (vorrang == v->vorrang && vorrang <= V_REGEL_DESIGN)
			return;
		if (strlen(v->wert) == wn && memcmp(v->wert, wert, wn) == 0) {
			v->vorrang = vorrang;
			if (wo_n == 0)
				v->wert[wn + 1] = 0;
			return;
		}
		if (vars_bytes + wn + 1 > VAR_MAX_BYTES)
			return;
		w = kopie2(wert, wn, wo, wo_n);
		if (w == NULL)
			return;
		vars_bytes = vars_bytes - strlen(v->wert) + wn;
		free(v->wert);
		v->wert = w;
		v->vorrang = vorrang;
		return;
	}
	if (vars_bytes + nn + wn + 2 > VAR_MAX_BYTES)
		return;
	v->name = kopie(name, nn);
	v->wert = kopie2(wert, wn, wo, wo_n);
	if (v->name == NULL || v->wert == NULL) {
		free(v->name);
		free(v->wert);
		v->name = v->wert = NULL;
		return;
	}
	v->vorrang = vorrang;
	vars_anzahl++;
	vars_bytes += nn + wn + 2;
}

/* Kommentar, Zeichenkette oder Zeichen nach „\“ ab `i` überspringen: neue
 * Stelle, sonst `i` */
SCHNELL static size_t ueberspringen_ab(const char *s, size_t n, size_t i)
{
	if (s[i] == '\\' && i + 1 < n)
		return i + 2;
	if (i + 1 < n && s[i] == '/' && s[i + 1] == '*') {
		size_t j;
		for (j = i + 2; j + 1 < n; j++)
			if (s[j] == '*' && s[j + 1] == '/')
				return j + 2;
		return n;
	}
	if (s[i] == '"' || s[i] == '\'') {
		char q = s[i];
		size_t j;
		for (j = i + 1; j < n; j++) {
			if (s[j] == '\\') {
				j++;
				continue;
			}
			if (s[j] == q || s[j] == '\n')
				return j + 1;
		}
		return n;
	}
	return i;
}

void ns_zwischendurch(void); /* c/spaet.c */
/* K350: Die Stylesheets einer grossen Seite umzuschreiben dauert am Board über
 * eine Sekunde; dazwischen wirkt das Kreuz */
static inline void luft(void)
{
	static unsigned n;
	if ((++n & 255) == 0)
		ns_zwischendurch();
}

/* (steht vor jedem Zeichen eines Stylesheets, fast nie gibt es etwas) */
static inline size_t ueberspringen(const char *s, size_t n, size_t i)
{
	const char c = s[i];
	return c != '/' && c != '"' && c != '\'' && c != '\\' ? i : ueberspringen_ab(s, n, i);
}

/* Vorspann eines Blocks (Selektor oder @-Regel) einordnen */
enum block { B_REGEL, B_REGEL_WURZEL, B_MEDIA, B_DURCHLAESSIG, B_ANDERE };

static bool wurzel_selektor(const char *s, size_t n)
{
	size_t i = 0, a;
	bool ja = false;
	/* jeder Teil der Liste muss :root, html, body oder * sein */
	while (i < n) {
		while (i < n && (isspace((unsigned char)s[i]) || s[i] == ','))
			i++;
		a = i;
		while (i < n && s[i] != ',')
			i++;
		if (i > a) {
			size_t e = i;
			while (e > a && isspace((unsigned char)s[e - 1]))
				e--;
			/* `:root,::backdrop`; allein ist es keine Wurzel */
			if (e - a == 10 && strncmp(s + a, "::backdrop", 10) == 0)
				continue;
			ja = true;
			if (!((e - a == 5 && strncmp(s + a, ":root", 5) == 0) || (e - a == 4 && strncmp(s + a, "html", 4) == 0) ||
			      (e - a == 4 && strncmp(s + a, "body", 4) == 0) || (e - a == 1 && s[a] == '*') ||
			      (e - a == 5 && strncmp(s + a, ":host", 5) == 0)))
				return false;
		}
	}
	return ja;
}

/* kommt `w` in s[0..n) vor? (memmem gibt es nicht überall) */
static bool enthaelt(const char *s, size_t n, const char *w)
{
	size_t m = strlen(w), i;
	for (i = 0; i + m <= n; i++)
		if (strncasecmp(s + i, w, m) == 0)
			return true;
	return false;
}

/* Steht „dark“ im Vorspann (Selektor oder @media-Bedingung)? */
static bool dunkel(const char *s, size_t n)
{
	return enthaelt(s, n, "dark");
}

/* `color-scheme` am Wurzelelement: Was dort steht, gilt auch für die Farben,
 * die die Seite dem Browser überlässt (c/design.c). −1: Es steht nichts da */
static int schema = -1;
static uint8_t schema_vorrang;

int ns_css_schema(void)
{
	return schema;
}

/* Heisst dieser Wert jetzt dunkel? („light dark“: wie das System) */
bool ns_schema_dunkel(const char *s, size_t n)
{
	return dunkel(s, n) && (ns_dunkel() || !enthaelt(s, n, "light"));
}

static enum block einordnen(const char *s, size_t n)
{
	while (n > 0 && isspace((unsigned char)*s)) {
		s++;
		n--;
	}
	while (n > 0 && isspace((unsigned char)s[n - 1]))
		n--;
	if (n > 0 && s[0] == '@') {
		if (n >= 6 && strncmp(s, "@media", 6) == 0)
			return B_MEDIA;
		if ((n >= 9 && strncmp(s, "@supports", 9) == 0) || (n >= 6 && strncmp(s, "@layer", 6) == 0) ||
		    (n >= 10 && strncmp(s, "@container", 10) == 0) || (n >= 9 && strncmp(s, "@document", 9) == 0))
			return B_DURCHLAESSIG;
		return B_ANDERE;
	}
	return wurzel_selektor(s, n) ? B_REGEL_WURZEL : B_REGEL;
}

/* Fragt die Medienabfrage s[0..n) nach dem Design? 0: nein, 1: ja, und sie
 * gilt, −1: Sie gilt nicht. (Alles andere darin prüft libcss.) */
static int design_abfrage(const char *s, size_t n)
{
	static const char wort[] = "prefers-color-scheme";
	const size_t wl = sizeof wort - 1;
	size_t i = 0;
	int aus = 0;
	while (i < n) {
		/* ein Teil bis zum Komma; „not“ davor kehrt ihn um */
		bool nicht = false, gilt = true, fragt = false;
		for (; i < n && s[i] != ','; i++) {
			size_t a, e;
			bool ja;
			if (i + 3 < n && strncasecmp(s + i, "not", 3) == 0 && (i == 0 || !isalnum((unsigned char)s[i - 1])) && !isalnum((unsigned char)s[i + 3]))
				nicht = true;
			if (i + wl > n || strncasecmp(s + i, wort, wl) != 0)
				continue;
			for (a = i + wl; a < n && (isspace((unsigned char)s[a]) || s[a] == ':'); a++)
				;
			for (e = a; e < n && isalpha((unsigned char)s[e]); e++)
				;
			/* (ohne Wert: Kennt der Browser die Frage?) */
			ja = e == a || (ns_dunkel() ? e - a == 4 && strncasecmp(s + a, "dark", 4) == 0 : e - a == 5 && strncasecmp(s + a, "light", 5) == 0);
			fragt = true;
			gilt &= ja;
			i = e - 1;
		}
		if (i < n)
			i++;
		if (!fragt)
			continue;
		if (gilt != nicht)
			return 1;
		aus = -1;
	}
	return aus;
}

int ns_css_schema(void);
bool ns_schema_dunkel(const char *s, size_t n);
/* Steht `w` (l Byte) als eigenes Wort in `liste`? */
static bool wort_in(const char *liste, const char *w, size_t l)
{
	const char *e = liste + strlen(liste);
	for (const char *p = liste; l > 0 && (size_t)(e - p) >= l; p++)
		if (*p == *w && memcmp(p, w, l) == 0 && (p == liste || isspace((unsigned char)p[-1])) && (p[l] == '\0' || isspace((unsigned char)p[l])))
			return true;
	return false;
}

static bool liste_passt(bool body, const char *s, size_t n, bool ganz, int tiefe);

static size_t name_ende(const char *s, size_t n, size_t i)
{
	while (i < n && (isalnum((unsigned char)s[i]) || s[i] == '-' || s[i] == '_' || (unsigned char)s[i] >= 0x80))
		i++;
	return i;
}

/* Trifft der Selektor s[0..n) ohne Kombinator <html> bzw. <body>? */
static bool wurzel_trifft(bool body, const char *s, size_t n, int tiefe)
{
	char wert[256];
	size_t i = name_ende(s, n, 0);
	if (n == 0 || tiefe > 3 || (i > 0 && (i != 4 || strncasecmp(s, body ? "body" : "html", 4) != 0)))
		return false;
	if (i == 0 && s[0] == '*')
		i = 1;
	while (i < n) {
		char art = s[i++];
		size_t a = i, e = name_ende(s, n, i);
		if (art == '.' && e > a) {
			if (!ns_wurzel_attribut(body, "class", 5, wert, sizeof wert) || !wort_in(wert, s + a, e - a))
				return false;
			i = e;
		} else if (art == '#' && e > a) {
			if (!ns_wurzel_attribut(body, "id", 2, wert, sizeof wert) || strlen(wert) != e - a || memcmp(wert, s + a, e - a) != 0)
				return false;
			i = e;
		} else if (art == '[' && e > a) {
			const char *zu = memchr(s + e, ']', n - e);
			size_t wa = e, we, l;
			char op;
			bool ja;
			if (zu == NULL || !ns_wurzel_attribut(body, s + a, e - a, wert, sizeof wert))
				return false;
			i = (size_t)(zu - s) + 1;
			op = s[wa] == '=' || s[wa] == ']' ? s[wa] : s[wa + 1] == '=' ? s[wa++] : 0;
			if (op == ']')
				continue;
			wa++;
			we = i - 1;
			if (s[wa] == '"' || s[wa] == '\'') {
				const char *q = memchr(s + wa + 1, s[wa], we - wa - 1);
				if (q == NULL)
					return false;
				we = (size_t)(q - s);
				wa++;
			}
			l = we - wa;
			switch (op) {
			case '=':
				ja = strlen(wert) == l && memcmp(wert, s + wa, l) == 0;
				break;
			case '^':
			case '|':
				ja = strncmp(wert, s + wa, l) == 0 && (op == '^' || wert[l] == '\0' || wert[l] == '-');
				break;
			case '~':
				ja = wort_in(wert, s + wa, l);
				break;
			default:
				return false;
			}
			if (!ja)
				return false;
		} else if (art == ':' && e > a) {
			size_t l = e - a, offen = 1, k;
			if (e >= n || s[e] != '(') {
				if (body || !((l == 4 && strncmp(s + a, "root", 4) == 0) || (l == 4 && strncmp(s + a, "host", 4) == 0)))
					return false;
				i = e;
				continue;
			}
			for (k = e + 1; k < n && offen > 0; k++)
				offen += (s[k] == '(') - (s[k] == ')');
			if (offen > 0)
				return false;
			i = k;
			if (l == 3 && strncmp(s + a, "not", 3) == 0) {
				if (liste_passt(body, s + e + 1, k - e - 2, true, tiefe + 1))
					return false;
			} else if (!((l == 2 && strncmp(s + a, "is", 2) == 0) || (l == 5 && strncmp(s + a, "where", 5) == 0)) ||
				   !liste_passt(body, s + e + 1, k - e - 2, true, tiefe + 1)) {
				return false;
			}
		} else {
			return false;
		}
	}
	return true;
}

/* … einer aus der Liste s[0..n)? `ganz`: der ganze Selektor, sonst nur sein
 * erster Teil (`.dark` in `.dark .karte`) */
static bool liste_passt(bool body, const char *s, size_t n, bool ganz, int tiefe)
{
	size_t i = 0;
	while (i < n) {
		size_t a, e, klammern = 0;
		while (i < n && (isspace((unsigned char)s[i]) || s[i] == ','))
			i++;
		for (a = i; i < n && (klammern > 0 || s[i] != ','); i++) {
			klammern += s[i] == '(' || s[i] == '[';
			klammern -= klammern > 0 && (s[i] == ')' || s[i] == ']');
		}
		for (e = i; e > a && isspace((unsigned char)s[e - 1]); e--)
			;
		if (!ganz) {
			size_t k;
			for (k = a, klammern = 0; k < e && (klammern > 0 || !(isspace((unsigned char)s[k]) || s[k] == '>')); k++) {
				klammern += s[k] == '(' || s[k] == '[';
				klammern -= klammern > 0 && (s[k] == ')' || s[k] == ']');
			}
			e = k;
		}
		if (e > a && wurzel_trifft(body, s + a, e - a, tiefe))
			return true;
	}
	return false;
}

static bool wurzel_passt(const char *s, size_t n, bool ganz)
{
	return liste_passt(false, s, n, ganz, 0) || liste_passt(true, s, n, ganz, 0);
}

/* Worin ein Block steht */
struct umfeld {
	bool media;
	bool fremd; /* gehört zum Design, das nicht gilt */
	bool design; /* … zu dem, das gilt: wie ausserhalb jeder Abfrage */
	bool nie; /* die Abfrage gilt auf diesem Gerät nie */
};

static int breite_abfrage(const char *s, size_t n);

/* Block mit dem Vorspann s[0..n) im Umfeld `u` */
static struct umfeld hinein(struct umfeld u, enum block b, const char *s, size_t n)
{
	const int d = b == B_MEDIA ? design_abfrage(s, n) : 0, breite = b == B_MEDIA ? breite_abfrage(s, n) : 0;
	u.media |= b == B_MEDIA && breite <= 0;
	u.nie |= breite < 0;
	if (d != 0) {
		u.fremd |= d < 0;
		u.design |= d > 0;
	} else if (!ns_dunkel() || b == B_MEDIA) {
		u.fremd |= dunkel(s, n);
	}
	return u;
}

/* Vorrang der eigenen Eigenschaften einer Regel mit dem Selektor s[0..n) */
static uint8_t vorrang_von(struct umfeld u, const char *s, size_t n)
{
	bool wurzel = einordnen(s, n) == B_REGEL_WURZEL;
	if (u.fremd)
		return V_FREMD;
	if (ns_dunkel()) {
		wurzel = wurzel || wurzel_passt(s, n, true);
		if (!wurzel && dunkel(s, n))
			return wurzel_passt(s, n, false) ? V_REGEL_DESIGN : V_FREMD;
	} else if (!wurzel) {
		/* GitHub hat je Design ein Stylesheet (`[data-light-theme=…]`):
		 * Nur das zählt, das <html> nennt */
		char wert[256];
		while (n > 0 && isspace((unsigned char)*s)) {
			s++;
			n--;
		}
		if (n > 0 && *s == '[' && ns_wurzel_attribut(false, s + 1, name_ende(s, n, 1) - 1, wert, sizeof wert)) {
			if (!wurzel_passt(s, n, false))
				return V_FREMD;
			wurzel = wurzel_passt(s, n, true);
		} else if (n > 5 && (strncasecmp(s, "html", 4) == 0 || strncasecmp(s, ":root", 5) == 0) &&
			   (memchr(s, '.', n) != NULL || memchr(s, '[', n) != NULL) && wurzel_passt(s, n, true)) {
			/* von Haus aus dunkel, `html.light` oder `:root[data-theme=light]`
			 * setzt ein Skript (lichess.org, esphome.io) */
			return V_WURZEL_DESIGN;
		}
	}
	/* Helle und dunkle Farben in eigenen Stylesheets: Welches zuerst ankommt,
	 * ist Zufall */
	if (wurzel && u.design && memchr(s, '[', n) != NULL)
		return V_WURZEL_DESIGN;
	if (wurzel)
		return u.media && !u.design ? V_WURZEL_MEDIA : V_WURZEL;
	return u.design ? V_REGEL_DESIGN : V_REGEL;
}

static bool leer(const char *s, size_t n)
{
	while (n > 0 && isspace((unsigned char)s[n - 1]))
		n--;
	return n == 0;
}

/* Klasse der Regel s[0..n) für gilt(): "" gilt überall, "?" unklar */
static const char *klasse_von(const char *s, size_t n, int vorrang, size_t *kn)
{
	size_t i = 1;
	while (n > 0 && isspace((unsigned char)*s)) {
		s++;
		n--;
	}
	while (n > 0 && isspace((unsigned char)s[n - 1]))
		n--;
	while (i < n && s[i] != ',' && namenszeichen(s[i]))
		i++;
	*kn = 0;
	if (vorrang >= V_WURZEL_MEDIA || memchr(s, '.', n) == NULL || wurzel_passt(s, n, true))
		return "";
	*kn = s[0] == '.' && i > 1 && i <= VAR_NAME_MAX && (i == n || s[i] == ',') ? i : 1;
	return *kn > 1 ? s : "?";
}

#define TIEFE 24

static size_t wert_ende(const char *s, size_t n, size_t i);

/* Animationen (@keyframes), an deren Ende nichts mehr zu sehen ist. Hier läuft
 * keine; eine weisse Abdeckung, die sich nach 3 s wegblendet, bliebe sonst für
 * immer über der Seite (swissinfo.ch). */
static char ausblender[256]; /* „name1 name2 “ */

static bool laenge(const char *s, size_t n, double *zahl, char *einheit, size_t platz);
static bool gleich_wort(const char *s, size_t n, const char *w);
static void trimmen(const char **s, size_t *n);

/* Schrift an <html>: Danach zählt `rem` in `calc(100% - 32rem)` */
static void wurzel_rem(const char *sel, size_t sn, const char *w, size_t wn)
{
	double z;
	char e[8];
	trimmen(&sel, &sn);
	trimmen(&w, &wn);
	if (!(gleich_wort(sel, sn, "html") || gleich_wort(sel, sn, ":root")) || !laenge(w, wn, &z, e, sizeof e) || z <= 0)
		return;
	if (e[0] == '%')
		rem_px = z * .16;
	else if (strcasecmp(e, "px") == 0)
		rem_px = z;
	else if (strcasecmp(e, "rem") == 0 || strcasecmp(e, "em") == 0)
		rem_px = z * 16;
}

static void ausblender_merken(const char *kopf, size_t n, const char *sel, size_t sn, const char *name, size_t nn, const char *w, size_t wn)
{
	size_t a = 0, da = strlen(ausblender);
	while (wn > 0 && isspace((unsigned char)*w)) {
		w++;
		wn--;
	}
	while (sn > 0 && isspace((unsigned char)sel[sn - 1]))
		sn--;
	if (!(enthaelt(sel, sn, "100%") || (sn >= 2 && strncasecmp(sel + sn - 2, "to", 2) == 0)))
		return;
	if (!((nn == 7 && strncasecmp(name, "opacity", 7) == 0) || (nn == 5 && strncasecmp(name, "width", 5) == 0) ||
	      (nn == 6 && strncasecmp(name, "height", 6) == 0)
		      ? wn > 0 && w[0] == '0' && strtod(w, NULL) == 0
		      : (nn == 10 && strncasecmp(name, "visibility", 10) == 0 && enthaelt(w, wn, "hidden")) ||
				(nn == 7 && strncasecmp(name, "display", 7) == 0 && enthaelt(w, wn, "none"))))
		return;
	/* „@keyframes name“ */
	while (n > 0 && isspace((unsigned char)kopf[n - 1]))
		n--;
	for (a = n; a > 0 && !isspace((unsigned char)kopf[a - 1]);)
		a--;
	if (n - a + 2 < sizeof ausblender - da && !wort_in(ausblender, kopf + a, n - a)) {
		memcpy(ausblender + da, kopf + a, n - a);
		memcpy(ausblender + da + n - a, " ", 2);
	}
}

/* Eigene Eigenschaften im Text sammeln; `inline` = style-Attribut (eine
 * Deklarationsliste ohne Selektor, V_REGEL) */
static bool von_wurzel; /* der Text ist das `style` von <html> oder <body> */

static void sammeln(const char *s, size_t n, bool inline_stil)
{
	struct umfeld stapel[TIEFE];
	const struct umfeld oben = { 0 };
	size_t tiefe = 0, i = 0, vorspann = 0;
	bool in_regel = inline_stil;
	/* Selektor der Regel; ihr Vorrang erst, wenn sie eine Eigenschaft setzt */
	size_t sel = 0, sel_n = 0;
	int vorrang = von_wurzel ? V_WURZEL_STIL : V_REGEL;
	const char *wo = "";
	size_t wo_n = 0;
	size_t bild = 0, bild_n = 0, bild_tiefe = 0; /* in @keyframes: ihr Kopf */
	while (i < n) {
		luft();
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			/* (ein Kommentar davor gehört nicht zum Selektor) */
			if (s[i] == '/' && !in_regel && leer(s + vorspann, i - vorspann))
				vorspann = j;
			i = j;
			continue;
		}
		if (in_regel) {
			/* Deklaration: Leerraum, Name, ':' */
			size_t a, e, k;
			while (i < n && (isspace((unsigned char)s[i]) || s[i] == ';'))
				i++;
			if (i >= n)
				break;
			/* ein Kommentar auf eigener Zeile: nicht Teil des Namens */
			if (ueberspringen(s, n, i) != i)
				continue;
			if (s[i] == '}') {
				if (tiefe > 0)
					tiefe--;
				in_regel = false;
				vorspann = ++i;
				continue;
			}
			a = i;
			while (i < n && s[i] != ':' && s[i] != ';' && s[i] != '}' && s[i] != '{')
				i++;
			if (i >= n)
				break;
			e = i;
			k = i + 1;
			while (e > a && isspace((unsigned char)s[e - 1]))
				e--;
			if (s[i] == ':') {
				/* bis „{“ ist es ein Selektor (`&:hover {`) */
				const bool wert = inline_stil || (e - a > 2 && s[a] == '-' && s[a + 1] == '-');
				do
					i = wert_ende(s, n, i + 1);
				while (wert && i < n && s[i] == '{');
			}
			if (i < n && s[i] == '{') {
				/* verschachtelte Regel (CSS Nesting): als normale Regel */
				struct umfeld u = hinein(tiefe > 0 ? stapel[tiefe - 1] : oben, einordnen(s + a, i - a), s + a, i - a);
				if (tiefe < TIEFE)
					stapel[tiefe++] = u;
				vorrang = u.fremd ? V_FREMD : u.design ? V_REGEL_DESIGN : V_REGEL;
				wo = "?";
				wo_n = 1;
				i++;
				continue;
			}
			if (s[k - 1] != ':' || (tiefe > 0 && stapel[tiefe - 1].nie))
				continue;
			if (bild_tiefe != 0)
				ausblender_merken(s + bild, bild_n, s + sel, sel_n, s + a, e - a, s + k, i - k);
			if (e - a > 2 && s[a] == '-' && s[a + 1] == '-') {
				if (vorrang < 0)
					vorrang = vorrang_von(tiefe > 0 ? stapel[tiefe - 1] : oben, s + sel, sel_n);
				if (wo == NULL)
					wo = klasse_von(s + sel, sel_n, vorrang, &wo_n);
				var_setzen(s + a, e - a, s + k, i - k, (uint8_t)vorrang, wo, wo_n);
				/* (auch die Klasse neben :root: `:root, .hell { … }`) */
				if ((wo_n > 1 || (!inline_stil && vorrang >= V_WURZEL)) && vorrang != V_FREMD)
					setzer_merken(s + a, e - a, s + k, i - k, s + sel, sel_n);
			} else if (!inline_stil && (tiefe == 0 || !(stapel[tiefe - 1].media || stapel[tiefe - 1].fremd || stapel[tiefe - 1].design)) && e - a == 9 && strncasecmp(s + a, "font-size", 9) == 0) {
				wurzel_rem(s + sel, sel_n, s + k, i - k);
			} else if (!inline_stil && e - a == 12 && strncasecmp(s + a, "color-scheme", 12) == 0) {
				if (vorrang < 0)
					vorrang = vorrang_von(tiefe > 0 ? stapel[tiefe - 1] : oben, s + sel, sel_n);
				if (vorrang >= V_WURZEL_MEDIA && vorrang >= schema_vorrang) {
					schema_vorrang = (uint8_t)vorrang;
					schema = ns_schema_dunkel(s + k, i - k);
				}
			}
			continue;
		}
		if (s[i] == '{') {
			enum block b = einordnen(s + vorspann, i - vorspann);
			struct umfeld u = hinein(tiefe > 0 ? stapel[tiefe - 1] : oben, b, s + vorspann, i - vorspann);
			if (tiefe < TIEFE)
				stapel[tiefe++] = u;
			if (b == B_ANDERE && enthaelt(s + vorspann, i - vorspann, "keyframes")) {
				bild = vorspann;
				bild_n = i - vorspann;
				bild_tiefe = tiefe;
			}
			if (b == B_REGEL || b == B_REGEL_WURZEL) {
				in_regel = true;
				sel = vorspann;
				sel_n = i - vorspann;
				vorrang = -1;
				wo = NULL;
			}
			vorspann = ++i;
			continue;
		}
		if (s[i] == '}') {
			if (tiefe == bild_tiefe)
				bild_tiefe = 0;
			if (tiefe > 0)
				tiefe--;
			vorspann = ++i;
			continue;
		}
		if (s[i] == ';') {
			/* @import, @charset … */
			vorspann = ++i;
			continue;
		}
		i++;
	}
}

/* ------------------------------------------------------ var() */

SCHNELL static bool namenszeichen(char c)
{
	return isalnum((unsigned char)c) || c == '-' || c == '_' || (unsigned char)c >= 0x80;
}

/* Ende der Klammer, die bei `i` (nach „(“) offen ist: Stelle der „)“ */
SCHNELL static size_t klammer_ende(const char *s, size_t n, size_t i)
{
	size_t tiefe = 1;
	while (i < n) {
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			i = j;
			continue;
		}
		if (s[i] == '(')
			tiefe++;
		else if (s[i] == ')' && --tiefe == 0)
			return i;
		i++;
	}
	return n;
}

static void var_ersetzen(struct puffer *aus, const char *s, size_t n, int tiefe);

/* So viel dürfen die var() eines Texts noch kosten (Zeichen lesen und
 * schreiben). Eigenschaften, die einander vielfach enthalten, wüchsen sonst
 * ohne Ende; der Text bleibt dann, wie er ist. */
static size_t var_rest;

/* Regel, für die gerade ersetzt wird: ihr Selektor und die Angaben, deren
 * eigene Eigenschaften vor allen anderen gelten */
static struct {
	const char *sel, *text;
	size_t sel_n, text_n;
	bool treffer; /* eine kam aus `text` */
} ort;

/* `--name` in den Angaben der Regel: die letzte gilt */
static bool eigen_suchen(const char *name, size_t nn, const char **w, size_t *wn)
{
	const char *s = ort.text;
	size_t i, e, d;
	*w = NULL;
	for (i = 0; i < ort.text_n; i = e + 1) {
		e = wert_ende(s, ort.text_n, i);
		while (i < e && isspace((unsigned char)s[i]))
			i++;
		if (e - i <= nn || memcmp(s + i, name, nn) != 0 || namenszeichen(s[i + nn]))
			continue;
		for (d = i + nn; d < e && s[d] != ':'; d++)
			;
		*w = s + d + (d < e);
		*wn = e - d - (d < e);
	}
	return *w != NULL;
}

/* Gilt am Ort, was in der Regel der Klasse `k` steht? 1: ja (`.karte` für
 * `.karte__text`), -1: nein, sie ist eine Abwandlung (`.knopf--rot` für
 * `.knopf`), 0: unklar */
static int gilt(const char *k)
{
	const size_t n = strlen(k);
	size_t i, e, m;
	int r = n == 0;
	for (i = 0; i < ort.sel_n && r <= 0; i = e) {
		e = i + 1;
		if (ort.sel[i] != '.')
			continue;
		while (e < ort.sel_n && namenszeichen(ort.sel[e]))
			e++;
		m = e - i < n ? e - i : n;
		if (memcmp(ort.sel + i, k, m) != 0)
			continue;
		if (m == n && (e - i == n || ort.sel[i + n] == '-' || ort.sel[i + n] == '_'))
			r = 1;
		else if (m < n && (k[m] == '-' || k[m] == '_'))
			r = -1;
	}
	return r;
}

/* `var(` bei `i` (Stelle nach der Klammer `a`): ersetzt nach `aus`, liefert
 * die Stelle nach der „)“; false = unverändert lassen */
static bool ein_var(struct puffer *aus, const char *s, size_t n, size_t a, size_t *weiter, int tiefe)
{
	size_t e = klammer_ende(s, n, a), i = a, nb, ne, l;
	struct variable *v = NULL;
	const char *w = NULL;
	if (e - a + 32 > var_rest) {
		aus->fehler = true;
		return false;
	}
	var_rest -= e - a + 32;
	if (e >= n || tiefe > 32)
		return false;
	if (dabei != NULL)
		dabei->eigen = true;
	while (i < e && isspace((unsigned char)s[i]))
		i++;
	nb = i;
	while (i < e && namenszeichen(s[i]))
		i++;
	ne = i;
	if (ne - nb < 3 || s[nb] != '-' || s[nb + 1] != '-')
		return false;
	while (i < e && isspace((unsigned char)s[i]))
		i++;
	/* Wer so tief ist, nennt sich selbst (`--x: var(--x, 1rem)`, so stellt
	 * Wikipedia die Grösse seiner Symbole ein) und gilt als nicht gesetzt */
	if (tiefe > 8) {
		w = NULL;
	} else if (eigen_suchen(s + nb, ne - nb, &w, &l)) {
		ort.treffer = true;
		while (l > 0 && isspace((unsigned char)*w)) {
			w++;
			l--;
		}
	} else if ((v = var_suchen(s + nb, ne - nb, false)) != NULL) {
		const int g = gilt(v->wert + strlen(v->wert) + 1);
		/* (Nennt eine Abwandlung selbst einen Wert ohne Ersatz, gibt es ihn
		 * am Element: `.liste--rot { --f: var(--rot) }`, `--rot` steht in
		 * `.liste--bunt`) */
		if (g > 0 || ((g == 0 || (tiefe > 0 && ort.treffer)) && !(i < e && s[i] == ',')))
			l = strlen(w = v->wert);
	}
	if (tiefe <= 8 && (v != NULL ? v->vorrang == V_FREMD : w == NULL))
		fehlt(s + nb, ne - nb, v != NULL);
	/* `--x: initial` heisst nicht gesetzt: Es gilt der Ersatz */
	if (w != NULL && !(l == 7 && strncasecmp(w, "initial", 7) == 0)) {
		const size_t kostet = l + ort.text_n / 16;
		var_rest -= kostet < var_rest ? kostet : var_rest;
		var_ersetzen(aus, w, l, tiefe + 1);
		vars_ersetzt++;
	} else if (i < e && s[i] == ',') {
		var_ersetzen(aus, s + i + 1, e - i - 1, tiefe + 1);
		vars_ersetzt++;
	} else {
		vars_unbekannt++;
		return false;
	}
	*weiter = e + 1;
	return true;
}

static void var_ersetzen(struct puffer *aus, const char *s, size_t n, int tiefe)
{
	size_t i = 0;
	while (i < n && !aus->fehler) {
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			if (s[i] != '/')
				p_text(aus, s + i, j - i); /* Zeichenketten bleiben, Kommentare fallen weg */
			i = j;
			continue;
		}
		if (i + 4 <= n && (s[i] == 'v' || s[i] == 'V') && strncasecmp(s + i, "var(", 4) == 0 &&
		    (i == 0 || !namenszeichen(s[i - 1]))) {
			size_t weiter;
			if (ein_var(aus, s, n, i + 4, &weiter, tiefe)) {
				i = weiter;
				continue;
			}
		}
		p_zeichen(aus, s[i]);
		i++;
	}
}

/* -------------------------------- calc(), min(), max(), clamp() */

struct wert {
	double z;
	char einheit[8]; /* "" = ohne */
	bool ok;
	double p; /* bei „50% - 8px“: die Prozente */
};

struct leser {
	const char *s;
	size_t i, n;
	int tiefe; /* offene Klammern, höchstens 32 (Stapel) */
};

static void l_leer(struct leser *l)
{
	while (l->i < l->n && isspace((unsigned char)l->s[l->i]))
		l->i++;
}

static struct wert ausdruck(struct leser *l);

/* So viele px sind eine Einheit ungefähr, 0: unbekannt. Schrift 16, die Seite
 * 640 × 330, ein Kasten (für `%`) etwas schmaler als sie. */
static double je_einheit(const char *e)
{
	static const struct {
		char name[4];
		float px;
	} E[] = { { "px", 1 }, { "rem", 16 }, { "em", 16 }, { "vw", 6.4f }, { "vh", 3.3f }, { "pt", 4 / 3.f }, { "ch", 8 }, { "%", 5.8f } };
	for (size_t k = 0; k < sizeof E / sizeof E[0]; k++)
		if (strcmp(e, E[k].name) == 0)
			return E[k].px;
	return 0;
}

static double in_px(const struct wert *w)
{
	return w->z * (w->einheit[0] ? je_einheit(w->einheit) : 1) + w->p * 5.8;
}

/* `rem + px`, `rem + vw`, …: beide in dieselbe Einheit, wenn es geht in (r)em,
 * sie folgt der Schrift. (Mit `vh` nicht: Solche Kästen haben sonst feste
 * Höhen, und ihr Inhalt läuft über den nächsten.) */
static bool angleichen(struct wert *a, struct wert *b)
{
	const char *ziel = strchr(a->einheit, 'e') != NULL ? a->einheit : strchr(b->einheit, 'e') != NULL ? b->einheit : "px";
	const double za = je_einheit(a->einheit), zb = je_einheit(b->einheit), z = je_einheit(ziel);
	char e[sizeof a->einheit];
	if (za <= 0 || zb <= 0 || z <= 0 || strcmp(a->einheit, "vh") == 0 || strcmp(b->einheit, "vh") == 0)
		return false;
	strcpy(e, ziel);
	a->z *= za / z;
	b->z *= zb / z;
	strcpy(a->einheit, e);
	strcpy(b->einheit, e);
	return true;
}

/* Beginnt s[i..n) mit einer Rechnung? Länge des Namens samt Klammer, sonst 0 */
static size_t rechnung(const char *s, size_t i, size_t n)
{
	static const char *const NAMEN[] = { "calc(", "min(", "max(", "clamp(" };
	for (size_t k = 0; k < sizeof NAMEN / sizeof NAMEN[0]; k++) {
		const size_t m = strlen(NAMEN[k]);
		if (n - i > m && strncasecmp(s + i, NAMEN[k], m) == 0)
			return m;
	}
	return 0;
}

/* `min()`, `max()` und `clamp(kleinstes, gewünscht, grösstes)` bei der Stelle
 * nach der Klammer: das Mass, das ungefähr gilt */
static struct wert eines_davon(struct leser *l, char art)
{
	struct wert w = { 0, "", false }, x;
	int k = 0;
	do {
		x = ausdruck(l);
		l_leer(l);
		if (!x.ok || l->i >= l->n)
			return (struct wert){ 0, "", false };
		if (k == 0 || (art == 'i' ? in_px(&x) < in_px(&w) : art == 'a' || k == 1 ? in_px(&x) > in_px(&w) : in_px(&x) < in_px(&w)))
			w = x;
		k++;
	} while (l->s[l->i++] == ',');
	w.ok = l->s[l->i - 1] == ')' && (art != 'l' || k == 3);
	return w;
}

static struct wert faktor(struct leser *l)
{
	struct wert w = { 0, "", false };
	char *ende;
	char zahl[40];
	size_t a, k;
	l_leer(l);
	if (l->i >= l->n)
		return w;
	k = rechnung(l->s, l->i, l->n);
	if (k > 0 && k != 5) {
		const char art = (char)tolower((unsigned char)l->s[l->i + 1]); /* mIn, mAx, cLamp */
		if (l->tiefe >= 32)
			return w;
		l->i += k;
		l->tiefe++;
		w = eines_davon(l, art);
		l->tiefe--;
		return w;
	}
	if (l->n - l->i > 4 && strncasecmp(l->s + l->i, "env(", 4) == 0) {
		/* Ränder neben Kerben: Dieses Gerät hat keine */
		l->i = klammer_ende(l->s, l->n, l->i + 4);
		l->i += l->i < l->n;
		return (struct wert){ 0, "px", true };
	}
	if (l->s[l->i] == '(' || (l->n - l->i >= 5 && strncasecmp(l->s + l->i, "calc(", 5) == 0)) {
		if (l->tiefe >= 32)
			return w;
		l->i += l->s[l->i] == '(' ? 1 : 5;
		l->tiefe++;
		w = ausdruck(l);
		l->tiefe--;
		l_leer(l);
		if (l->i >= l->n || l->s[l->i] != ')') {
			w.ok = false;
			return w;
		}
		l->i++;
		return w;
	}
	a = l->i;
	if (l->s[l->i] == '-' || l->s[l->i] == '+')
		l->i++;
	while (l->i < l->n && (isdigit((unsigned char)l->s[l->i]) || l->s[l->i] == '.'))
		l->i++;
	if (l->i - a == 0 || l->i - a >= sizeof zahl)
		return w;
	memcpy(zahl, l->s + a, l->i - a);
	zahl[l->i - a] = 0;
	w.z = strtod(zahl, &ende);
	if (*ende != 0)
		return w;
	k = 0;
	while (l->i < l->n && (isalpha((unsigned char)l->s[l->i]) || l->s[l->i] == '%') && k < sizeof w.einheit - 1)
		w.einheit[k++] = (char)tolower((unsigned char)l->s[l->i++]);
	w.einheit[k] = 0;
	if (l->i < l->n && (isalpha((unsigned char)l->s[l->i]) || l->s[l->i] == '%'))
		return w; /* Einheit zu lang */
	w.ok = true;
	return w;
}

static struct wert term(struct leser *l)
{
	struct wert a = faktor(l);
	while (a.ok) {
		char op;
		struct wert b;
		l_leer(l);
		if (l->i >= l->n || (l->s[l->i] != '*' && l->s[l->i] != '/'))
			break;
		op = l->s[l->i++];
		b = faktor(l);
		if (!b.ok) {
			a.ok = false;
			break;
		}
		if (op == '*') {
			if (a.einheit[0] && b.einheit[0]) {
				a.ok = false;
				break;
			}
			a.p = a.einheit[0] ? a.p * b.z : a.z * b.p;
			if (!a.einheit[0])
				memcpy(a.einheit, b.einheit, sizeof a.einheit);
			a.z *= b.z;
		} else {
			if (b.einheit[0] || b.z == 0) {
				a.ok = false;
				break;
			}
			a.z /= b.z;
			a.p /= b.z;
		}
	}
	return a;
}

static struct wert ausdruck(struct leser *l)
{
	struct wert a = term(l);
	while (a.ok) {
		char op;
		struct wert b;
		l_leer(l);
		if (l->i >= l->n || (l->s[l->i] != '+' && l->s[l->i] != '-'))
			break;
		op = l->s[l->i++];
		b = term(l);
		if (!b.ok) {
			a.ok = false;
			break;
		}
		/* gleiche Einheit; 0 ohne Einheit passt zu jeder */
		if (strcmp(a.einheit, b.einheit) != 0) {
			if (!b.einheit[0] && b.z == 0)
				memcpy(b.einheit, a.einheit, sizeof b.einheit);
			else if (!a.einheit[0] && a.z == 0)
				memcpy(a.einheit, b.einheit, sizeof a.einheit);
			else if (a.einheit[0] && b.einheit[0] && (a.einheit[0] == '%' || b.einheit[0] == '%')) {
				struct wert *v = a.einheit[0] == '%' ? &a : &b;
				v->p = v->z;
				v->z = 0;
				memcpy(v->einheit, v == &a ? b.einheit : a.einheit, sizeof v->einheit);
			} else if (!angleichen(&a, &b)) {
				a.ok = false;
				break;
			}
		}
		a.z = op == '+' ? a.z + b.z : a.z - b.z;
		a.p = op == '+' ? a.p + b.p : a.p - b.p;
	}
	return a;
}

/* Punkte neben den Prozenten von „50% - 8px“; sonst false */
static bool gemischt(const struct wert *w, double *px)
{
	const bool em = strcmp(w->einheit, "em") == 0 || strcmp(w->einheit, "rem") == 0;
	*px = w->z * (em ? w->einheit[0] == 'r' ? rem_px : 16 : 1);
	return w->p != 0 && (em || strcmp(w->einheit, "px") == 0);
}

/* Rechnet der Seitenaufbau bei dieser Eigenschaft Prozent und Punkte zusammen? */
static bool rechnet_genau(const char *name, size_t n)
{
	static const char *const A[] = { "margin", "padding", "flex", "left", "right", "top", "bottom", "inset", "text-indent", "width", "height", "min-width", "max-width" };
	for (size_t i = 0; i < sizeof A / sizeof A[0]; i++) {
		size_t m = strlen(A[i]);
		if (n >= m && strncasecmp(name, A[i], m) == 0 && (n == m || (i < 3 && name[m] == '-')))
			return true;
	}
	return false;
}

static bool genau; /* calc_rechnen() darf prozent_punkte() liefern */

/* „p% + px“ in einer Zahl, siehe ns_prozent() in c/raster.c. libcss schneidet
 * nach 1/1024 ab, darum ein Viertel davon mehr. */
static bool prozent_punkte(struct wert *w, double px)
{
	const double v = floor(px * 4 + 1e-6), p = floor(w->p * 256 + 1e-6);
	if (!genau || fabs(v) > 8000 || fabs(p) > 65000)
		return false;
	w->z = (((v + 8192) * 131072) + p + 65536 + .25) / 1024;
	return true;
}

/* calc-Inhalt s[0..n) ausrechnen; true und Text nach `aus` */
static bool calc_rechnen(const char *s, size_t n, struct puffer *aus)
{
	struct leser l = { s, 0, n, 0 };
	struct wert w = ausdruck(&l);
	char t[48];
	double px;
	int stellen = 4;
	l_leer(&l);
	if (!w.ok || l.i != n)
		return false;
	if (w.p != 0) {
		/* Der Kasten ist noch unbekannt: eher schmal, damit neben dem
		 * Rest noch alles in die Zeile passt */
		if (!gemischt(&w, &px))
			return false;
		if (px == 0) {
			w.z = w.p;
		} else if (prozent_punkte(&w, px)) {
			stellen = 6;
		} else if (w.p >= 99) {
			p_text(aus, "auto", 4);
			return true;
		} else {
			w.z = w.p + px / (px < 0 ? 3.2 : 6.4);
			if (w.z <= 0)
				return false;
		}
		strcpy(w.einheit, "%");
	}
	snprintf(t, sizeof t, "%.*f", stellen, w.z);
	/* Nullen am Ende weg */
	{
		size_t k = strlen(t);
		while (k > 0 && t[k - 1] == '0')
			t[--k] = 0;
		if (k > 0 && t[k - 1] == '.')
			t[--k] = 0;
		if (strcmp(t, "-0") == 0)
			strcpy(t, "0");
	}
	p_text(aus, t, strlen(t));
	p_text(aus, w.einheit, strlen(w.einheit));
	return true;
}

/* ------------------------------------- rgb()/hsl() und Eigenschaften */

/* Farbton mit Einheit („37deg“, „.5turn“) in Grad; false: ohne Einheit */
static bool farbton(const char *s, size_t n, double *grad)
{
	static const struct {
		const char *name;
		double mal;
	} e[] = { { "deg", 1 }, { "grad", 0.9 }, { "rad", 57.29578 }, { "turn", 360 } };
	char z[24], *ende;
	size_t i;
	if (n >= sizeof z)
		return false;
	memcpy(z, s, n);
	z[n] = 0;
	*grad = strtod(z, &ende);
	for (i = 0; ende != z && i < sizeof e / sizeof e[0]; i++) {
		if (strcasecmp(ende, e[i].name) == 0) {
			*grad *= e[i].mal;
			return true;
		}
	}
	return false;
}

static bool farbe_lesen(const char *s, size_t n, uint32_t *f);

/* `rgb(from #012 r g b / .9)`: dieselbe Farbe mit anderer Deckkraft (dw.com) */
static bool farbe_von(const char *s, size_t n, struct puffer *aus)
{
	size_t a = 5, e, k;
	uint32_t f;
	double d = 1;
	char t[40];
	const char *const RGB = "rgb";
	if (n < 12 || strncasecmp(s, "from ", 5) != 0)
		return false;
	while (a < n && isspace((unsigned char)s[a]))
		a++;
	for (e = a; e < n && !isspace((unsigned char)s[e]); e++)
		if (s[e] == '(')
			e = klammer_ende(s, n, e + 1);
	if (e >= n || !farbe_lesen(s + a, e - a, &f))
		return false;
	for (k = 0; k < 3; k++) {
		while (e < n && isspace((unsigned char)s[e]))
			e++;
		if (e >= n || (s[e++] | 32) != RGB[k])
			return false;
	}
	while (e < n && (isspace((unsigned char)s[e]) || s[e] == '/'))
		e++;
	if (e < n) {
		char z[24], *ende;
		if (n - e >= sizeof z)
			return false;
		memcpy(z, s + e, n - e);
		z[n - e] = 0;
		d = strtod(z, &ende);
		if (ende == z)
			return false;
		d = *ende == '%' ? d / 100 : d;
	} else {
		d = (f >> 24) / 255.0;
	}
	snprintf(t, sizeof t, "rgba(%u,%u,%u,%.3g)", (unsigned)(f >> 16 & 255), (unsigned)(f >> 8 & 255), (unsigned)(f & 255), d < 0 ? 0 : d > 1 ? 1 : d);
	p_text(aus, t, strlen(t));
	return true;
}

/* Leerzeichen-Schreibweise „rgb(a b c / d)“ → „rgba(a,b,c,d)“, Farbton ohne
 * Einheit; Inhalt s[0..n). false: bleibt, wie es ist */
static bool farbe_umschreiben(const char *name, size_t nn, const char *s, size_t n, struct puffer *aus)
{
	const char *teil[4];
	size_t laenge[4], k = 0, i = 0;
	bool alpha = false, ton;
	double grad = 0;
	const bool komma = memchr(s, ',', n) != NULL;
	if ((name[0] | 32) == 'r' && farbe_von(s, n, aus))
		return true;
	while (i < n && k < 4) {
		while (i < n && (isspace((unsigned char)s[i]) || s[i] == ','))
			i++;
		if (i < n && s[i] == '/') {
			if (k != 3)
				return false;
			alpha = true;
			i++;
			continue;
		}
		if (i >= n)
			break;
		teil[k] = s + i;
		while (i < n && !isspace((unsigned char)s[i]) && s[i] != '/' && s[i] != ',')
			i++;
		laenge[k] = (size_t)(s + i - teil[k]);
		k++;
	}
	while (i < n && isspace((unsigned char)s[i]))
		i++;
	ton = k > 0 && (name[0] == 'h' || name[0] == 'H') && farbton(teil[0], laenge[0], &grad);
	if (i != n || k < 3 || (komma ? !ton : (k == 4) != alpha))
		return false;
	p_text(aus, name, nn);
	if (k == 4 && name[nn - 1] != 'a')
		p_zeichen(aus, 'a');
	p_zeichen(aus, '(');
	for (i = 0; i < k; i++) {
		if (i)
			p_zeichen(aus, ',');
		/* Alpha in Prozent → Zahl (libcss erwartet 0..1) */
		if (i == 3 && laenge[3] > 1 && teil[3][laenge[3] - 1] == '%') {
			char t[24], z[24];
			size_t m = laenge[3] - 1 < sizeof z - 1 ? laenge[3] - 1 : sizeof z - 1;
			memcpy(z, teil[3], m);
			z[m] = 0;
			snprintf(t, sizeof t, "%.3g", strtod(z, NULL) / 100.0);
			p_text(aus, t, strlen(t));
		} else if (i == 0 && ton) {
			char t[24];
			snprintf(t, sizeof t, "%.5g", fmod(grad, 360) + (grad < 0 ? 360 : 0));
			p_text(aus, t, strlen(t));
		} else {
			p_text(aus, teil[i], laenge[i]);
		}
	}
	p_zeichen(aus, ')');
	return true;
}

static const char *const LOGISCH[][2] = {
	{ "margin-inline-start", "margin-left" },   { "margin-inline-end", "margin-right" },
	{ "margin-block-start", "margin-top" },     { "margin-block-end", "margin-bottom" },
	{ "padding-inline-start", "padding-left" }, { "padding-inline-end", "padding-right" },
	{ "padding-block-start", "padding-top" },   { "padding-block-end", "padding-bottom" },
	{ "inset-inline-start", "left" },           { "inset-inline-end", "right" },
	{ "inset-block-start", "top" },             { "inset-block-end", "bottom" },
	{ "inline-size", "width" },                 { "block-size", "height" },
	{ "min-inline-size", "min-width" },         { "max-inline-size", "max-width" },
	{ "min-block-size", "min-height" },         { "max-block-size", "max-height" },
	{ "border-inline-start", "border-left" },   { "border-inline-end", "border-right" },
	{ "border-block-start", "border-top" },     { "border-block-end", "border-bottom" },
	{ "border-inline-start-width", "border-left-width" }, { "border-inline-end-width", "border-right-width" },
	{ "border-inline-start-style", "border-left-style" }, { "border-inline-end-style", "border-right-style" },
	{ "border-inline-start-color", "border-left-color" }, { "border-inline-end-color", "border-right-color" },
	{ "border-block-start-width", "border-top-width" },   { "border-block-end-width", "border-bottom-width" },
	{ "border-block-start-color", "border-top-color" },   { "border-block-end-color", "border-bottom-color" },
};

static unsigned calc_gerechnet, farben_umgeschrieben, logisch_umbenannt;

/* Beginnt s[i..n) mit `w` (ohne Gross/Klein), ohne Namenszeichen davor? */
SCHNELL static bool beginnt(const char *s, size_t i, size_t n, const char *w)
{
	size_t m;
	/* (steht vor fast jedem Zeichen einer Vorlage) */
	if (i >= n || ((s[i] ^ *w) & ~32) != 0)
		return false;
	m = strlen(w);
	return n - i >= m && strncasecmp(s + i, w, m) == 0 && (i == 0 || !namenszeichen(s[i - 1]));
}

/* ------------------------------------------- Y3: Ecken, Schatten, Grid */

static unsigned y3_radius, y3_schatten, y3_grid, y3_verworfen;

/* Ende eines Werts ab `i`: Stelle von ';' oder '}' ausserhalb von Klammern */
/* (auch vor „{“: Dann war es ein Selektor wie `a:hover`) */
SCHNELL static size_t wert_ende(const char *s, size_t n, size_t i)
{
	size_t tiefe = 0;
	while (i < n) {
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			i = j;
			continue;
		}
		if (s[i] == '(')
			tiefe++;
		else if (s[i] == ')' && tiefe > 0)
			tiefe--;
		else if (tiefe == 0 && (s[i] == ';' || s[i] == '}' || s[i] == '{'))
			return i;
		i++;
	}
	return n;
}

/* Wörter eines Werts (Leerzeichen bzw. `trenner` ausserhalb von Klammern) */
#define WOERTER 16
struct woerter {
	const char *w[WOERTER];
	size_t l[WOERTER];
	size_t n;
};

static void zerlegen(const char *s, size_t n, char trenner, struct woerter *w)
{
	size_t i = 0;
	w->n = 0;
	while (i < n && w->n < WOERTER) {
		size_t a, tiefe = 0;
		while (i < n && (isspace((unsigned char)s[i]) || s[i] == trenner))
			i++;
		if (i >= n)
			break;
		a = i;
		while (i < n) {
			if (s[i] == '(')
				tiefe++;
			else if (s[i] == ')' && tiefe > 0)
				tiefe--;
			else if (tiefe == 0 && (s[i] == trenner || (trenner == ' ' && isspace((unsigned char)s[i]))))
				break;
			i++;
		}
		while (i > a && isspace((unsigned char)s[i - 1]) && trenner != ' ')
			i--;
		w->w[w->n] = s + a;
		w->l[w->n] = i - a;
		w->n++;
		while (i < n && s[i] != trenner && !(trenner == ' ' && isspace((unsigned char)s[i])))
			i++;
	}
}

/* Zahl mit Einheit (`4px`, `-2.5em`, `50%`, `0`); false = keine Länge */
static bool laenge(const char *s, size_t n, double *zahl, char *einheit, size_t platz)
{
	char z[32];
	char *ende;
	size_t m = n < sizeof z - 1 ? n : sizeof z - 1, e;
	if (n == 0 || !(isdigit((unsigned char)s[0]) || s[0] == '-' || s[0] == '+' || s[0] == '.'))
		return false;
	memcpy(z, s, m);
	z[m] = 0;
	*zahl = strtod(z, &ende);
	if (ende == z)
		return false;
	e = (size_t)(ende - z);
	if (m - e >= platz)
		return false;
	memcpy(einheit, z + e, m - e);
	einheit[m - e] = 0;
	return einheit[0] == 0 || einheit[0] == '%' || isalpha((unsigned char)einheit[0]);
}

static bool gleich_wort(const char *s, size_t n, const char *w)
{
	return strlen(w) == n && strncasecmp(s, w, n) == 0;
}

/* eine Deklaration „name:wert[ !important]“ ausgeben (ohne ';' am Ende –
 * der folgt aus dem Text bzw. trennt die nächste) */
static void dekl(struct puffer *aus, bool *erste, const char *name, const char *w, size_t wn, bool wichtig)
{
	if (!*erste)
		p_zeichen(aus, ';');
	*erste = false;
	p_text(aus, name, strlen(name));
	p_zeichen(aus, ':');
	p_text(aus, w, wn);
	if (wichtig)
		p_text(aus, " !important", 11);
}

static void dekl_s(struct puffer *aus, bool *erste, const char *name, const char *w, bool wichtig)
{
	dekl(aus, erste, name, w, strlen(w), wichtig);
}

/* `border-radius` (Kurzform, bis zum '/'): grösster Radius, welche Ecken */
static void radius(struct puffer *aus, const char *s, size_t n, bool wichtig)
{
	struct woerter w;
	double z[4] = { 0, 0, 0, 0 }, beste = 0;
	char e[8], beste_e[8] = "px";
	const char *quelle = NULL;
	size_t quelle_l = 0, k, m = n;
	bool ecke[4], erste = true, prozent = false;
	const char *schraeg = memchr(s, '/', n);
	if (schraeg != NULL)
		m = (size_t)(schraeg - s);
	zerlegen(s, m, ' ', &w);
	y3_radius++;
	for (k = 0; k < w.n && k < 4; k++) {
		if (!laenge(w.w[k], w.l[k], &z[k], e, sizeof e) || z[k] < 0) {
			z[k] = 0;
			continue;
		}
		if (z[k] > beste) {
			beste = z[k];
			memcpy(beste_e, e, sizeof e);
			quelle = w.w[k];
			quelle_l = w.l[k];
			prozent = e[0] == '%';
		}
	}
	/* oben links, oben rechts, unten rechts, unten links */
	if (w.n == 1)
		z[1] = z[2] = z[3] = z[0];
	else if (w.n == 2) {
		z[2] = z[0];
		z[3] = z[1];
	} else if (w.n == 3)
		z[3] = z[1];
	for (k = 0; k < 4; k++)
		ecke[k] = z[k] > 0;
	if (quelle == NULL) {
		dekl_s(aus, &erste, "column-width", "auto", wichtig);
		dekl_s(aus, &erste, "column-count", "auto", wichtig);
		return;
	}
	if (prozent) {
		char t[16];
		long p = lround(beste);
		snprintf(t, sizeof t, "%ld", p < 1 ? 1 : p > 100 ? 100 : p);
		dekl_s(aus, &erste, "column-width", "auto", wichtig);
		dekl_s(aus, &erste, "column-count", t, wichtig);
	} else {
		dekl(aus, &erste, "column-width", quelle, quelle_l, wichtig);
		dekl_s(aus, &erste, "column-count", "auto", wichtig);
	}
	(void)beste_e;
	dekl_s(aus, &erste, "page-break-before",
	       ecke[0] && ecke[1] ? "auto" : ecke[0] ? "left" : ecke[1] ? "right" : "avoid", wichtig);
	dekl_s(aus, &erste, "page-break-after",
	       ecke[3] && ecke[2] ? "auto" : ecke[3] ? "left" : ecke[2] ? "right" : "avoid", wichtig);
}

/* Langform einer Ecke: 0 nimmt die Ecke weg (die andere oben bzw. unten
 * bleibt), sonst gilt der Radius */
static void radius_ecke(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig)
{
	struct woerter w;
	double z = 0;
	char e[8];
	bool erste = true, oben = nn > 10 && strncasecmp(name, "border-top", 10) == 0;
	bool links = enthaelt(name, nn, "left");
	zerlegen(s, n, ' ', &w);
	y3_radius++;
	if (w.n == 0 || !laenge(w.w[0], w.l[0], &z, e, sizeof e))
		return;
	if (z <= 0) {
		dekl_s(aus, &erste, oben ? "page-break-before" : "page-break-after", links ? "right" : "left", wichtig);
		return;
	}
	if (e[0] == '%') {
		char t[16];
		long p = lround(z);
		snprintf(t, sizeof t, "%ld", p < 1 ? 1 : p > 100 ? 100 : p);
		dekl_s(aus, &erste, "column-count", t, wichtig);
	} else {
		dekl(aus, &erste, "column-width", w.w[0], w.l[0], wichtig);
	}
}

/* `box-shadow`: von den äusseren Schatten der weichste (davor steht oft noch
 * ein feiner Ring), bei gleichen der erste */
static void schatten(struct puffer *aus, const char *s, size_t n, bool wichtig)
{
	struct woerter liste, w;
	size_t i, k, j, bester = SIZE_MAX;
	double weich = -1;
	bool erste = true;
	zerlegen(s, n, ',', &liste);
	y3_schatten++;
	/* erst wählen, dann (i == liste.n) schreiben */
	for (i = 0; i <= liste.n; i++) {
		double z[4] = { 0, 0, 0, 0 };
		const char *l[4] = { NULL, NULL, NULL, NULL };
		size_t ll[4] = { 0, 0, 0, 0 }, nz = 0;
		const char *farbe = NULL;
		size_t farbe_l = 0;
		bool innen = false;
		char e[8], t[24];
		if ((k = i < liste.n ? i : bester) == SIZE_MAX)
			break;
		zerlegen(liste.w[k], liste.l[k], ' ', &w);
		for (j = 0; j < w.n; j++) {
			if (gleich_wort(w.w[j], w.l[j], "inset"))
				innen = true;
			else if (nz < 4 && laenge(w.w[j], w.l[j], &z[nz], e, sizeof e)) {
				l[nz] = w.w[j];
				ll[nz] = w.l[j];
				nz++;
			} else {
				farbe = w.w[j];
				farbe_l = w.l[j];
			}
		}
		if (innen || nz < 2 || (farbe != NULL && (gleich_wort(farbe, farbe_l, "#0000") || gleich_wort(farbe, farbe_l, "transparent"))) ||
		    (z[0] == 0 && z[1] == 0 && z[2] <= 0 && z[3] <= 0))
			continue;
		if (i < liste.n) {
			if (z[2] > weich) {
				weich = z[2];
				bester = i;
			}
			continue;
		}
		/* Vorzeichen in der Art des Spaltenstrichs (c/ecken.c) */
		dekl_s(aus, &erste, "column-rule-style",
		       z[0] < 0 && z[1] < 0 ? "double" : z[1] < 0 ? "solid" : z[0] < 0 ? "dashed" : "dotted", wichtig);
		dekl(aus, &erste, "column-gap", l[0] + (l[0][0] == '-' || l[0][0] == '+'), ll[0] - (l[0][0] == '-' || l[0][0] == '+'), wichtig);
		dekl(aus, &erste, "column-rule-width", l[1] + (l[1][0] == '-' || l[1][0] == '+'), ll[1] - (l[1][0] == '-' || l[1][0] == '+'), wichtig);
		/* Unschärfe in Punkten + 1 (orphans muss positiv sein), höchstens
		 * 200, dazu 256-mal, wie viel grösser (bis 127) oder kleiner (128
		 * mehr) als die Box er ist; em/rem mit 16 px */
		{
			long u, g;
			for (j = 2; j < nz; j++)
				if (laenge(l[j], ll[j], &z[j], e, sizeof e) && (strcasecmp(e, "em") == 0 || strcasecmp(e, "rem") == 0))
					z[j] *= 16;
			u = z[2] > 0 ? lround(z[2] < 200 ? z[2] : 200) : 0;
			g = lround(z[3] > 127 ? 127 : z[3] < -127 ? -127 : z[3]);
			snprintf(t, sizeof t, "%ld", u + 1 + 256 * (g < 0 ? 128 - g : g));
			dekl_s(aus, &erste, "orphans", t, wichtig);
		}
		if (farbe != NULL) {
			/* rgb()/hsl() in Leerzeichen-Schreibweise wie in Punkt 4 */
			struct puffer f = { 0 };
			size_t nn = farbe_l > 4 && farbe[3] == '(' ? 3 : farbe_l > 5 && farbe[4] == '(' ? 4 : 0;
			if (nn == 0 || farbe[farbe_l - 1] != ')' ||
			    !(strncasecmp(farbe, "rgb", 3) == 0 || strncasecmp(farbe, "hsl", 3) == 0) ||
			    !farbe_umschreiben(farbe, nn, farbe + nn + 1, farbe_l - nn - 2, &f)) {
				f.n = 0;
				p_text(&f, farbe, farbe_l);
			}
			if (!f.fehler && f.d != NULL)
				dekl(aus, &erste, "column-rule-color", f.d, f.n, wichtig);
			free(f.d);
		} else {
			dekl_s(aus, &erste, "column-rule-color", "currentColor", wichtig);
		}
		return;
	}
	if (bester == SIZE_MAX)
		dekl_s(aus, &erste, "column-rule-style", "none", wichtig);
}

/* Mass `s[0..n)`, auch als `calc()`; false = keine Länge */
static bool mass(const char *s, size_t n, double *zahl, char *einheit, size_t platz)
{
	struct puffer p = { 0 };
	bool gut;
	if (rechnung(s, 0, n) == 0 || s[n - 1] != ')')
		return laenge(s, n, zahl, einheit, platz);
	gut = calc_rechnen(s, n, &p) && !p.fehler && laenge(p.d, p.n, zahl, einheit, platz);
	free(p.d);
	return gut;
}

/* Inhalt der Klammer, wenn s[0..n) „name(…)“ ist */
static bool klammer(const char *s, size_t n, const char *name, const char **innen, size_t *innen_n)
{
	size_t m = strlen(name);
	if (n < m + 2 || strncasecmp(s, name, m) != 0 || s[m] != '(' || s[n - 1] != ')')
		return false;
	*innen = s + m + 1;
	*innen_n = n - m - 2;
	return true;
}

/* `gap`, `row-gap`, `column-gap` (art: g, r, c) → c/raster.c */
static void abstand(struct puffer *aus, char art, const char *s, size_t n, bool wichtig)
{
	struct woerter w;
	bool erste = true;
	double z;
	char e[8], t[48];
	size_t k;
	zerlegen(s, n, ' ', &w);
	for (k = 0; k < w.n && k < 2; k++) {
		bool spalte = art == 'c' || (art == 'g' && k + 1 == (w.n < 2 ? 1 : 2));
		bool gut = mass(w.w[k], w.l[k], &z, e, sizeof e) && z >= 0;
		snprintf(t, sizeof t, "%.4g%s", gut ? z : 0, gut ? e : "");
		if (spalte) {
			dekl_s(aus, &erste, "outline-style", art == 'c' ? "dotted" : "solid", wichtig);
			dekl_s(aus, &erste, "outline-width", t, wichtig);
		}
		if (!spalte || (art == 'g' && w.n == 1))
			dekl_s(aus, &erste, "vertical-align", spalte ? "baseline" : t, wichtig);
	}
}

/* Eine Spur von `grid-template-columns` als Zähler: Einheit und Hundertstel */
static void spur(struct puffer *aus, const char *s, size_t n, int tiefe)
{
	static const char *const einheiten[] = { "fr", "px", "rem", "em", "vw", "vh" };
	const char *innen, *name = "au";
	struct woerter w;
	size_t innen_n, k;
	struct leser l = { s, 0, n, 0 };
	struct wert m;
	double z = 0, px = 0;
	char t[40];
	/* minmax(auto, 1300px): höchstens b, wo es enger ist weniger (c/raster.c) */
	if (tiefe == 0 && klammer(s, n, "minmax", &innen, &innen_n)) {
		zerlegen(innen, innen_n, ',', &w);
		if (w.n == 2 && w.l[1] > 2 && !gleich_wort(w.w[1] + w.l[1] - 2, 2, "fr") &&
		    (isdigit((unsigned char)w.w[1][0]) || w.w[1][0] == '.' || w.w[1][w.l[1] - 1] == ')')) {
			spur(aus, w.w[1], w.l[1], 1);
			p_text(aus, " min 0", 6);
			spur(aus, w.w[0], w.l[0], 1);
			return;
		}
	}
	/* minmax(a, b): b gilt; min()/max()/clamp(): das letzte Mass */
	if (tiefe < 4 && (klammer(s, n, "minmax", &innen, &innen_n) || klammer(s, n, "min", &innen, &innen_n) ||
			  klammer(s, n, "max", &innen, &innen_n) || klammer(s, n, "clamp", &innen, &innen_n))) {
		zerlegen(innen, innen_n, ',', &w);
		if (w.n > 0 && w.l[w.n - 1] < n) {
			spur(aus, w.w[w.n - 1], w.l[w.n - 1], tiefe + 1);
			return;
		}
	}
	m = ausdruck(&l);
	l_leer(&l);
	if (m.ok && l.i == n && (m.p == 0 || gemischt(&m, &px))) {
		z = m.p != 0 ? m.p : m.z;
		if (m.p != 0 || m.einheit[0] == '%')
			name = "pct";
		else if (m.einheit[0] == 0)
			name = "px";
		for (k = 0; m.p == 0 && k < sizeof einheiten / sizeof einheiten[0]; k++)
			if (strcmp(m.einheit, einheiten[k]) == 0)
				name = einheiten[k];
		if (strcmp(m.einheit, "ch") == 0) {
			name = "em";
			z /= 2;
		}
	}
	snprintf(t, sizeof t, " %s %ld", name, z > 0 && z < 20000 ? lround(z * 100) : 0L);
	p_text(aus, t, strlen(t));
	if (m.ok && m.p != 0 && fabs(px) < 20000) {
		snprintf(t, sizeof t, " ab %ld", lround(-px));
		p_text(aus, t, strlen(t));
	}
}

/* `grid-template-columns` als `counter-reset` (c/raster.c) */
#define SPALTEN_MAX 24
static void spalten(struct puffer *aus, const char *s, size_t n, bool wichtig)
{
	struct woerter w, spuren;
	struct puffer r = { 0 };
	bool erste = true, namen = false;
	size_t k, j, zahl = 0;
	y3_grid++;
	zerlegen(s, n, ' ', &w);
	for (k = 0; k < w.n && zahl < SPALTEN_MAX; k++) {
		const char *innen, *komma;
		size_t innen_n;
		long mal;
		/* Namen der Linie: „[inhalt-start seite-start]“ */
		if (w.w[k][0] == '[' || namen) {
			const char *a = w.w[k] + (w.w[k][0] == '['), *ende = w.w[k] + w.l[k];
			const size_t l = name_ende(a, (size_t)(ende - a), 0);
			namen = ende[-1] != ']';
			if (l > 0 && l < 48 && r.n < 1000) {
				p_text(&r, " l-", 3);
				p_text(&r, a, l);
				p_text(&r, " 0", 2);
			}
			continue;
		}
		if (!klammer(w.w[k], w.l[k], "repeat", &innen, &innen_n)) {
			spur(&r, w.w[k], w.l[k], 0);
			zahl++;
			continue;
		}
		while (innen_n > 0 && isspace((unsigned char)*innen)) {
			innen++;
			innen_n--;
		}
		komma = memchr(innen, ',', innen_n);
		if (komma == NULL)
			continue;
		zerlegen(komma + 1, (size_t)(innen + innen_n - komma - 1), ' ', &spuren);
		if (strncasecmp(innen, "auto-f", 6) == 0 && spuren.n > 0) {
			/* so viele Spalten, wie mit der Mindestbreite passen */
			const char *mm = spuren.w[0];
			size_t ml = spuren.l[0];
			struct woerter teile;
			bool dehnbar = klammer(mm, ml, "minmax", &mm, &ml);
			zerlegen(mm, ml, ',', &teile);
			r.n = 0;
			p_text(&r, innen[6] == 'i' && innen[7] == 'l' ? " fill" : " fit", innen[6] == 'i' && innen[7] == 'l' ? 5 : 4);
			p_text(&r, dehnbar ? " 1" : " 0", 2);
			if (teile.n > 0)
				spur(&r, dehnbar ? teile.w[0] : mm, dehnbar ? teile.l[0] : ml, 0);
			break;
		}
		mal = strtol(innen, NULL, 10);
		for (mal = mal < SPALTEN_MAX ? mal : SPALTEN_MAX; mal > 0 && zahl < SPALTEN_MAX; mal--)
			for (j = 0; j < spuren.n && zahl < SPALTEN_MAX; j++)
				if (spuren.w[j][0] != '[') {
					spur(&r, spuren.w[j], spuren.l[j], 0);
					zahl++;
				}
	}
	if (w.n == 1 && (gleich_wort(w.w[0], w.l[0], "none") || gleich_wort(w.w[0], w.l[0], "initial")))
		r.n = 0;
	if (r.fehler)
		aus->fehler = true;
	else if (r.n > 0)
		dekl(aus, &erste, "counter-reset", r.d + 1, r.n - 1, wichtig);
	else
		dekl_s(aus, &erste, "counter-reset", "none", wichtig);
	free(r.d);
}

/* Linien eines Kinds: `2 / span 3`, `-1`, `kopf`, `inhalt-start / inhalt-end`.
 * Zahlen nach `z` (Anfang, Ende, Spanne), Namen als Zähler nach `r`. */
static void linie(struct puffer *r, long *z, const char *s, size_t n, bool ende, bool allein)
{
	struct woerter w;
	long x;
	bool breit;
	zerlegen(s, n, ' ', &w);
	if (w.n == 0)
		return;
	breit = w.n > 1 && gleich_wort(w.w[0], w.l[0], "span");
	x = strtol(w.w[breit], NULL, 10);
	if (x != 0 && x > -100 && x < 100) {
		z[breit ? 2 : ende] = x;
	} else if (!breit && x == 0 && !gleich_wort(s, n, "auto") && name_ende(w.w[0], w.l[0], 0) == w.l[0] && w.l[0] < 48) {
		p_text(r, allein ? " s-" : ende ? " w-" : " v-", 3);
		p_text(r, w.w[0], w.l[0]);
		p_text(r, " 1", 2);
	}
}

/* `grid-column`, `grid-row` (auch -start/-end) und `grid-area`: Spalten als
 * `counter-increment`, Zeilen als `clip` (gilt nur für frei Gesetztes) */
static void lage(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig)
{
	static const char *const ZAEHLER[] = { " ab %ld", " bis %ld", " breit %ld" };
	struct woerter l;
	struct puffer r = { 0 }, namen = { 0 };
	long z[3] = { 0 }, y[3] = { 0 };
	const bool flaeche = enthaelt(name, nn, "area"), zeile = enthaelt(name, nn, "row"), ende = enthaelt(name, nn, "end");
	const bool teil = ende || enthaelt(name, nn, "start"); /* ersetzt nur seine Linie (build.rs, ns_teil) */
	bool erste = true;
	size_t k;
	char t[48];
	zerlegen(s, n, '/', &l);
	if (teil && !zeile)
		p_text(&r, ende ? " ns-teil 1" : " ns-teil 0", 10);
	if (flaeche && l.n == 1 && !isdigit((unsigned char)s[0])) {
		/* Bereich aus `grid-template-areas` */
		if (!gleich_wort(s, n, "auto") && name_ende(s, n, 0) == n && n < 48) {
			p_text(&r, " x-", 3);
			p_text(&r, s, n);
			p_text(&r, " 1", 2);
		}
	} else {
		/* Fläche: Zeile / Spalte / Zeile / Spalte */
		for (k = 0; k < l.n && k < (flaeche ? 4u : 2u); k++) {
			const bool zur_zeile = flaeche ? k % 2 == 0 : zeile;
			linie(zur_zeile ? &namen : &r, zur_zeile ? y : z, l.w[k], l.l[k], ende || (flaeche ? k / 2 : k) == 1, !flaeche && l.n == 1 && nn < 12);
		}
	}
	for (k = 0; k < 3; k++)
		if (z[k] != 0)
			p_text(&r, t, (size_t)snprintf(t, sizeof t, ZAEHLER[k], z[k]));
	if (!zeile && r.n > 0)
		dekl(aus, &erste, "counter-increment", r.d + 1, r.n - 1, wichtig);
	else if (!zeile)
		dekl_s(aus, &erste, "counter-increment", "none", wichtig);
	if (zeile || flaeche) {
		snprintf(t, sizeof t, "rect(%ldpx,%ldpx,%ldpx,%dpx)", y[0], y[1], y[2], !teil ? 0 : ende ? -7778 : -7777);
		dekl_s(aus, &erste, "clip", t, wichtig);
	}
	free(r.d);
	free(namen.d);
}

/* `grid-template-areas`: jede Zeile eine Zeichenkette, als `content` (das
 * NetSurf nur an `::before` und `::after` liest) */
static void bereiche(struct puffer *aus, const char *s, size_t n, bool wichtig)
{
	struct puffer r = { 0 };
	bool erste = true;
	size_t i = 0, j;
	while (i < n) {
		if ((s[i] == '"' || s[i] == '\'') && (j = ueberspringen(s, n, i)) != i) {
			p_text(&r, s + i, j - i);
			p_zeichen(&r, ' ');
			i = j;
		} else {
			i++;
		}
	}
	dekl_s(aus, &erste, "content", r.n > 0 ? r.d : "normal", wichtig);
	free(r.d);
}

/* `align-*`, `justify-*`, `place-*`: `start`/`end` kennt libcss nur als
 * `flex-start`/`flex-end`, die waagrechte Lage im Raster gar nicht */
static void ausrichten(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig)
{
	const char *was = memchr(name, '-', nn);
	bool erste = true, platz = name[0] == 'p', mitte;
	struct woerter w;
	const char *wert[2];
	size_t l[2], k;
	zerlegen(s, n, ' ', &w);
	if (w.n > 1 && (gleich_wort(w.w[0], w.l[0], "safe") || gleich_wort(w.w[0], w.l[0], "unsafe"))) {
		w.w[0] = w.w[1];
		w.l[0] = w.l[1];
		w.n = 1;
	}
	if (w.n == 0 || was == NULL)
		return;
	for (k = 0; k < 2; k++) {
		size_t q = k < w.n ? k : 0;
		wert[k] = w.w[q];
		l[k] = w.l[q];
		if (gleich_wort(wert[k], l[k], "start") || gleich_wort(wert[k], l[k], "left") || gleich_wort(wert[k], l[k], "normal"))
			wert[k] = k == 0 && wert[k][0] == 'n' && name[0] != 'j' ? "stretch" : "flex-start";
		else if (gleich_wort(wert[k], l[k], "end") || gleich_wort(wert[k], l[k], "right"))
			wert[k] = "flex-end";
		else
			continue;
		l[k] = strlen(wert[k]);
	}
	was++;
	nn -= (size_t)(was - name);
	mitte = gleich_wort(wert[1], l[1], "center");
	if (gleich_wort(was, nn, "content")) {
		if (name[0] != 'j')
			dekl(aus, &erste, "align-content", wert[0], l[0], wichtig);
		if (name[0] != 'a')
			dekl(aus, &erste, "justify-content", wert[1], l[1], wichtig);
		/* eine einzige Zelle in der Mitte: ihr Inhalt */
		if (platz && mitte) {
			dekl_s(aus, &erste, "align-items", "center", wichtig);
			dekl_s(aus, &erste, "column-span", "all", wichtig);
		}
		return;
	}
	if (gleich_wort(was, nn, "items")) {
		if (name[0] != 'j')
			dekl(aus, &erste, "align-items", wert[0], l[0], wichtig);
		if (name[0] != 'a')
			dekl_s(aus, &erste, "column-span", mitte ? "all" : "none", wichtig);
		return;
	}
	if (name[0] != 'j')
		dekl(aus, &erste, "align-self", wert[0], l[0], wichtig);
	/* nur im Raster (ns_raster_selbst in c/raster.c) */
	if (name[0] != 'a') {
		const size_t q = w.n > 1;
		dekl_s(aus, &erste, "outline-color",
		       mitte ? "#000003" : gleich_wort(wert[1], l[1], "flex-end") ? "#000002" :
		       gleich_wort(wert[1], l[1], "stretch") ? "#000004" :
		       gleich_wort(wert[1], l[1], "flex-start") && !gleich_wort(w.w[q], w.l[q], "normal") ? "#000001" : "#000000", wichtig);
	}
}

/* Deckt die Farbe s[0..n)? `rgb(0 0 0/.1)`, `rgba(0,0,0,.1)`, `#0001`, … */
static bool deckend(const char *s, size_t n)
{
	const char *auf = memchr(s, '(', n), *a;
	struct woerter w;
	double z;
	char e[8];
	if (auf == NULL)
		return !(s[0] == '#' && (n == 5 || n == 9)) && !gleich_wort(s, n, "transparent") && !gleich_wort(s, n, "currentcolor");
	if (s[n - 1] != ')')
		return false;
	n = (size_t)(s + n - ++auf) - 1;
	a = memchr(auf, '/', n);
	zerlegen(a ? a + 1 : auf, a ? (size_t)(auf + n - a) - 1 : n, a ? ' ' : ',', &w);
	if (!a && w.n < 4)
		return true;
	return w.n > 0 && laenge(w.w[w.n - 1], w.l[w.n - 1], &z, e, sizeof e) && z >= (e[0] == '%' ? 100 : 1);
}

/* Die Angaben der Regel um `s`: von *a bis *e, höchstens 2000 Zeichen weit */
static void regel_um(const char *s, const char *s0, size_t n0, const char **a, const char **e)
{
	for (*a = s; *a > s0 && s - *a < 2000 && (*a)[-1] != '{' && (*a)[-1] != '}'; --*a)
		;
	for (*e = s; *e < s0 + n0 && *e - s < 2000 && **e != '}'; ++*e)
		;
}

/* Trifft die Regel um `s` nur <html> oder <body>? Manche Seite versteckt sich
 * ganz, bis ihre Skripte so weit sind (`html:not(.hydrated)`), hier also oft
 * für immer. */
static bool ganze_seite(const char *s, const char *s0, size_t n0)
{
	const char *a, *e, *b, *w;
	int klammern = 0;
	bool neu = true;
	regel_um(s, s0, n0, &a, &e);
	if (a <= s0 || a[-1] != '{')
		return false;
	a--;
	for (b = a; b > s0 && a - b < 600 && strchr("{};/", b[-1]) == NULL; b--)
		;
	/* `w`: Anfang des letzten Elements im Teil der Liste */
	for (w = b; b <= a; b++) {
		if (b == a || (klammern == 0 && *b == ',')) {
			size_t l = strncasecmp(w, ":root", 5) == 0 ? 5 : strncasecmp(w, "html", 4) == 0 || strncasecmp(w, "body", 4) == 0 ? 4 : 0;
			if (l == 0 || namenszeichen(w[l]))
				return false;
			neu = true;
			continue;
		}
		klammern += (*b == '(' || *b == '[') - (*b == ')' || *b == ']');
		if (klammern == 0 && *b == ':' && (b[1] == ':' || strncasecmp(b + 1, "before", 6) == 0 || strncasecmp(b + 1, "after", 5) == 0))
			return false;
		if (klammern == 0 && (isspace((unsigned char)*b) || strchr(">+~", *b) != NULL)) {
			neu = true;
		} else if (neu) {
			w = b;
			neu = false;
		}
	}
	return true;
}

/* Versteckt die Regel um `s` (visibility), was erst beim Rollen erscheint (`.slide-up`,
 * `[data-aos]` …)? Das Skript dafür läuft hier oft nicht (Modul, Speicher
 * voll): Es ist gleich da, sonst bliebe die Seite leer. Was über anderem liegt
 * (Menü, Hinweis), bleibt versteckt. */
static bool erscheint_beim_rollen(const char *s, const char *s0, size_t n0)
{
	static const char *const woerter[] = {
		"slide-up", "slide-down", "slide-left", "slide-right", "slide-in", "slide-in-up", "slide-in-left", "slide-in-right",
		"fade-in", "fade-up", "fade-in-up", "fade-in-down", "fade-in-left", "fade-in-right", "fadein", "fadeinup",
		"zoom-in", "zoom-in-out", "reveal", "scroll-reveal", "js-reveal", "animate-on-scroll", "wow", "data-aos",
	};
	const char *a, *e, *b;
	regel_um(s, s0, n0, &a, &e);
	if (a <= s0 || a[-1] != '{' || enthaelt(a, (size_t)(e - a), "position") || enthaelt(a, (size_t)(e - a), "display"))
		return false;
	a--;
	for (b = a; b > s0 && a - b < 600 && strchr("{};/", b[-1]) == NULL; b--)
		;
	for (; b < a; b++) {
		if (*b != '.' && *b != '[')
			continue;
		for (size_t i = 0; i < sizeof woerter / sizeof *woerter; i++) {
			const char *k = b + 1 + strlen(woerter[i]);
			int klammern = 0;
			if (k > a || strncasecmp(b + 1, woerter[i], strlen(woerter[i])) != 0 || isalnum((unsigned char)*k) || *k == '-' || *k == '_')
				continue;
			/* nur, was die Regel selbst trifft: danach kommt kein anderes Element */
			for (k = b; k < a && *k != ',' && (klammern > 0 || (!isspace((unsigned char)*k) && strchr(">+~", *k) == NULL)); k++)
				klammern += (*k == '(' || *k == '[') - (*k == ')' || *k == ']');
			while (k < a && isspace((unsigned char)*k))
				k++;
			if (k == a || *k == ',')
				return true;
		}
	}
	return false;
}

/* Nennt die Regel um `s` eine Maske und keinen Verlauf dafür? */
static bool maske_da(const char *s, const char *s0, size_t n0)
{
	const char *a, *e;
	bool da = false;
	regel_um(s, s0, n0, &a, &e);
	for (; a + 4 < e; a++) {
		size_t l = 4;
		if ((*a | 32) != 'm' || strncasecmp(a, "mask", 4) != 0)
			continue;
		while (a + l < e && a[l] != ';')
			l++;
		if (enthaelt(a, l, "gradient(") && !enthaelt(a, l, "url("))
			return false;
		da = true;
		a += l - 1;
	}
	return da;
}

/* Bleibt der Verlauf bei s ein kleines Stück der Fläche (Strich unter einem
 * Verweis)? `background-size` und `no-repeat` stehen in derselben Regel wie
 * er, davor oder danach; der Text s0[0..n0) reicht so weit. */
static bool nur_stueck(const char *s, const char *s0, size_t n0)
{
	const char *a, *e, *g;
	struct woerter w;
	size_t k;
	regel_um(s, s0, n0, &a, &e);
	if (!enthaelt(a, (size_t)(e - a), "no-repeat"))
		return false;
	for (g = a; g + 16 < e && strncasecmp(g, "background-size:", 16) != 0; g++)
		;
	if (g + 16 >= e)
		return false;
	g += 16;
	for (k = 0; g + k < e && g[k] != ';' && g[k] != '!'; k++)
		;
	zerlegen(g, k, ' ', &w);
	for (k = 0; k < w.n; k++) {
		double z;
		char ein[8];
		if (laenge(w.w[k], w.l[k], &z, ein, sizeof ein) && !(ein[0] == '%' && z >= 100))
			return true;
	}
	return false;
}

/* Erste Farbe eines Verlaufs s[0..n); NULL, wenn ein Teil davon durchsichtig
 * ist (dann liegt er über etwas anderem) oder er nur als Strich dient */
static const char *verlauf_farbe(const char *s, size_t n, size_t *farbe_n)
{
	const char *auf = memchr(s, '(', n), *farbe = NULL;
	struct woerter stufen, w;
	size_t k;
	if (auf == NULL || s[n - 1] != ')')
		return NULL;
	zerlegen(auf + 1, (size_t)(s + n - auf - 2), ',', &stufen);
	for (k = 0; k < stufen.n; k++) {
		size_t l;
		zerlegen(stufen.w[k], stufen.l[k], ' ', &w);
		l = w.n > 0 ? w.l[0] : 0;
		if (l == 0 || !(w.w[0][0] == '#' || w.w[0][l - 1] == ')' ||
				(isalpha((unsigned char)w.w[0][0]) && !gleich_wort(w.w[0], l, "to") && !gleich_wort(w.w[0], l, "from") &&
				 !gleich_wort(w.w[0], l, "at") && !gleich_wort(w.w[0], l, "in") && !gleich_wort(w.w[0], l, "circle") &&
				 !gleich_wort(w.w[0], l, "ellipse") && !enthaelt(w.w[0], l, "-side") && !enthaelt(w.w[0], l, "-corner"))))
			continue;
		if (!deckend(w.w[0], l))
			return NULL;
		if (farbe != NULL)
			return l == *farbe_n && strncasecmp(farbe, w.w[0], l) == 0 ? NULL : farbe;
		farbe = w.w[0];
		*farbe_n = l;
	}
	return farbe;
}

/* Farbe neben dem Verlauf in der Kurzform: „#222 linear-gradient(…) no-repeat“ */
static const char *neben_verlauf(const char *s, size_t n, size_t *farbe_n)
{
	struct woerter w;
	size_t k;
	zerlegen(s, n, ' ', &w);
	for (k = 0; k < w.n; k++) {
		const char *c = w.w[k];
		const size_t l = w.l[k];
		if (l == 0 || enthaelt(c, l, "gradient(") || !(c[0] == '#' || isalpha((unsigned char)c[0])) || enthaelt(c, l, "repeat") ||
		    enthaelt(c, l, "-box") || enthaelt(c, l, "calc(") ||
		    wort_in("left right top bottom center fixed scroll local cover contain auto round space none", c, l) || !deckend(c, l))
			continue;
		*farbe_n = l;
		return c;
	}
	return NULL;
}

static void umschreiben(struct puffer *aus, const char *s, size_t n);
static const char *svg_regel; /* Regel, deren Farben svg_farben() sammelt */

/* Eine Seite von `background-size` als Zahl (Gegenstück: strecke() in
 * c/svg.c): -1 nichts, 0 auto, bis 700 px, bis 1100 Prozent, bis 1250 Zwanzigstel em, bis
 * 1399 Zwanzigstel rem */
static int groesse_zahl(const char *s, size_t n)
{
	double z;
	char e[8];
	int ab = 0, bis = 700;
	if (!mass(s, n, &z, e, sizeof e) || z < 0)
		return 0;
	if (e[0] == '%') {
		ab = 700;
		bis = 1100;
	} else if (strcasecmp(e, "em") == 0 || strcasecmp(e, "rem") == 0) {
		ab = (e[0] | 32) == 'e' ? 1100 : 1250;
		bis = ab + 149;
		z *= 20;
	} else if (e[0] != 0 && strcasecmp(e, "px") != 0) {
		return 0;
	}
	if (z == 0)
		return -1;
	z = z < 1 ? 1 : floor(z + .5);
	return z > bis - ab ? 0 : ab + (int)z;
}

/* `background-size` → `order`, das NetSurf nicht liest: Breite · 1400 + Höhe,
 * darüber `contain`, `cover` und kein Bild (eine Seite 0) */
static void bildgroesse(struct puffer *aus, bool *erste, const char *s, size_t n, bool wichtig)
{
	struct woerter w;
	int b, h;
	char t[16];
	zerlegen(s, n, ',', &w);
	if (w.n > 0)
		zerlegen(w.w[w.n - 1], w.l[w.n - 1], ' ', &w);
	b = w.n > 0 ? groesse_zahl(w.w[0], w.l[0]) : 0;
	h = w.n > 1 ? groesse_zahl(w.w[1], w.l[1]) : 0;
	snprintf(t, sizeof t, "%d",
		 b < 0 || h < 0 ? 1960003 : w.n == 0 ? 0 : gleich_wort(w.w[0], w.l[0], "contain") ? 1960001 : gleich_wort(w.w[0], w.l[0], "cover") ? 1960002 :
		 b * 1400 + h);
	dekl_s(aus, erste, "order", t, wichtig);
}

/* Kurzform mit Bild: „url(a)50%/contain no-repeat“ zerlegen; `vorn` ist alles
 * ohne die Grösse */
static void kurzform(const char *s, size_t n, struct puffer *vorn, struct puffer *groesse)
{
	struct puffer p = { 0 };
	struct woerter w;
	size_t k, j, nach = 0;
	double z;
	char e[8];
	for (k = 0; k < n; k = j) {
		j = ueberspringen(s, n, k);
		if (j == k && s[k] == '(')
			j = klammer_ende(s, n, k + 1) + 1;
		if (j == k)
			j++;
		j = j < n ? j : n;
		p_text(&p, " ", s[k] == '/');
		p_text(&p, s + k, j - k);
		p_text(&p, " ", s[k] == '/' || s[j - 1] == ')');
	}
	zerlegen(p.d ? p.d : "", p.n, ' ', &w);
	for (k = 0; k < w.n; k++) {
		const bool teil = nach > 0 && nach < 3 &&
				  (mass(w.w[k], w.l[k], &z, e, sizeof e) || rechnung(w.w[k], 0, w.l[k]) > 0 ||
				   gleich_wort(w.w[k], w.l[k], "auto") || gleich_wort(w.w[k], w.l[k], "contain") || gleich_wort(w.w[k], w.l[k], "cover"));
		if (gleich_wort(w.w[k], w.l[k], "/")) {
			nach = 1;
			continue;
		}
		nach = teil ? nach + 1 : nach > 0 ? 3 : 0;
		p_text(teil ? groesse : vorn, w.w[k], w.l[k]);
		p_zeichen(teil ? groesse : vorn, ' ');
	}
	free(p.d);
}

/* `background`, `background-image` mit Verlauf: libcss verwirft sie ganz, und
 * weisse Schrift stünde auf Weiss. Es gilt die letzte Lage ohne Verlauf, sonst
 * dessen erste Farbe. */
static bool hintergrund(struct puffer *aus, size_t nn, const char *s, size_t n, bool wichtig, const char *s0, size_t n0)
{
	struct woerter lagen;
	struct puffer p = { 0 };
	bool erste = true;
	size_t k, l;
	zerlegen(s, n, ',', &lagen);
	if (!enthaelt(s, n, "gradient(") && lagen.n < 2) {
		struct puffer g = { 0 }, w = { 0 };
		if (nn == 10 && !enthaelt(s, n, "url(") && !gleich_wort(s, n, "none") && maske_da(s, s0, n0)) {
			/* nur eine Farbe: Das Bild der Maske bleibt */
			dekl(aus, &erste, "background-color", s, n, wichtig);
			return true;
		}
		if (nn > 10 || !enthaelt(s, n, "url("))
			return false;
		/* Kurzform: libcss kennt keine Grösse darin */
		kurzform(s, n, &p, &g);
		bildgroesse(aus, &erste, g.d ? g.d : "", g.n, wichtig);
		umschreiben(&w, p.d ? p.d : "", p.n);
		dekl(aus, &erste, "background", w.d ? w.d : "", w.n, wichtig);
		free(w.d);
		free(g.d);
		free(p.d);
		return true;
	}
	/* das letzte Bild, sonst die letzte Farbe */
	for (k = lagen.n; k > 0; k--)
		if (enthaelt(lagen.w[k - 1], lagen.l[k - 1], "url("))
			break;
	for (l = lagen.n; k == 0 && l > 0; l--)
		if (!enthaelt(lagen.w[l - 1], lagen.l[l - 1], "gradient("))
			k = l;
	if (k > 0 && k < lagen.n && nn == 10 && !enthaelt(lagen.w[lagen.n - 1], lagen.l[lagen.n - 1], "gradient(")) {
		struct puffer q = { 0 };
		p_text(&q, lagen.w[k - 1], lagen.l[k - 1]);
		p_zeichen(&q, ' ');
		p_text(&q, lagen.w[lagen.n - 1], lagen.l[lagen.n - 1]);
		dekl(&p, &erste, "background", q.d ? q.d : "", q.n, wichtig);
		free(q.d);
	} else if (k > 0) {
		dekl(&p, &erste, nn > 10 ? "background-image" : "background", lagen.w[k - 1], lagen.l[k - 1], wichtig);
	} else if (lagen.n > 0) {
		/* Die Farbe darunter gilt, wo der Verlauf nur ein Stück deckt oder
		 * durchscheint, sonst seine erste */
		size_t dn = 0;
		const char *darunter = nn == 10 ? neben_verlauf(lagen.w[lagen.n - 1], lagen.l[lagen.n - 1], &dn) : NULL;
		const char *farbe = NULL;
		struct woerter w;
		if (!nur_stueck(s, s0, n0) && !(darunter != NULL && enthaelt(lagen.w[0], lagen.l[0], "px"))) {
			zerlegen(lagen.w[0], lagen.l[0], ' ', &w);
			for (k = 0; k < w.n && !enthaelt(w.w[k], w.l[k], "gradient("); k++)
				;
			farbe = k < w.n ? verlauf_farbe(w.w[k], w.l[k], &l) : NULL;
		}
		if (farbe == NULL) {
			farbe = darunter;
			l = dn;
		}
		if (farbe != NULL)
			dekl(&p, &erste, "background-color", farbe, l, wichtig);
	}
	umschreiben(aus, p.d ? p.d : "", p.n);
	free(p.d);
	return true;
}

/* `mask`, `mask-image` … mit einem Bild: Symbol in der Hintergrundfarbe. Es
 * wird zum Hintergrundbild, `page-break-inside` sagt, dass es nur die Form
 * gibt (ns_maske_an() in c/svg.c). */
static void maske(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig, const char *s0, size_t n0)
{
	const bool kurz = (name[nn - 1] | 32) == 'k';
	struct puffer v = { 0 }, g = { 0 }, ort_ = { 0 };
	struct woerter w;
	const char *wdh = "repeat";
	size_t k, wdh_n = 6;
	bool erste = true;
	double z;
	char e[8];
	/* (die Lage eines Verlaufs ist nicht die des Hintergrunds) */
	if (!kurz && !maske_da(s, s0, n0))
		return;
	if (enthaelt(name, nn, "-size"))
		bildgroesse(aus, &erste, s, n, wichtig);
	else if (enthaelt(name, nn, "-repeat"))
		dekl(aus, &erste, "background-repeat", s, n, wichtig);
	else if (enthaelt(name, nn, "-position"))
		dekl(aus, &erste, "background-position", s, n, wichtig);
	if (!kurz && !enthaelt(name, nn, "-image"))
		return;
	zerlegen(s, n, ',', &w);
	for (k = 0; k < w.n && !enthaelt(w.w[k], w.l[k], "url("); k++)
		;
	/* (`url(#a)` ist eine Maske in der Seite, kein Bild) */
	if (k == w.n || enthaelt(w.w[k], w.l[k], "url(#") || enthaelt(w.w[k], w.l[k], "url(\"#"))
		return;
	kurzform(w.w[k], w.l[k], &v, &g);
	zerlegen(v.d ? v.d : "", v.n, ' ', &w);
	dekl_s(aus, &erste, "page-break-inside", "avoid", wichtig);
	for (k = 0; k < w.n; k++) {
		if (enthaelt(w.w[k], w.l[k], "url(")) {
			dekl(aus, &erste, "background-image", w.w[k], w.l[k], wichtig);
		} else if (enthaelt(w.w[k], w.l[k], "repeat")) {
			wdh = w.w[k];
			wdh_n = w.l[k];
		} else if (wort_in("left right top bottom center", w.w[k], w.l[k]) || mass(w.w[k], w.l[k], &z, e, sizeof e)) {
			p_text(&ort_, w.w[k], w.l[k]);
			p_zeichen(&ort_, ' ');
		}
	}
	if (kurz) {
		dekl(aus, &erste, "background-repeat", wdh, wdh_n, wichtig);
		dekl(aus, &erste, "background-position", ort_.n > 0 ? ort_.d : "0 0", ort_.n > 0 ? ort_.n : 3, wichtig);
		bildgroesse(aus, &erste, g.d ? g.d : "", g.n, wichtig);
	}
	free(v.d);
	free(g.d);
	free(ort_.d);
}

/* vom Autor gesetzte Werte der Hilfseigenschaften (c/ecken.c, c/raster.c, c/svg.c) –
 * NetSurf liest sie ohnehin nicht. */
static const char *const HILFE[] = {
	"columns", "column-count", "column-width", "column-gap", "column-rule", "column-rule-color",
	"column-rule-style", "column-rule-width", "column-fill", "column-span", "orphans", "widows",
	"page-break-before", "page-break-after", "page-break-inside", "break-before", "break-after",
	"break-inside", "outline", "outline-width", "outline-style", "outline-color", "unicode-bidi", "counter-reset", "counter-increment",
	"table-layout", "quotes", "order", "fill-opacity", "background-attachment",
};

/* Steht `name: wert…` in der Regel s[0..n)? */
static bool steht(const char *s, size_t n, const char *name, const char *wert)
{
	const size_t m = strlen(name), l = strlen(wert);
	size_t i, k;
	for (i = 0; i + m < n; i++) {
		if ((i > 0 && namenszeichen(s[i - 1])) || strncasecmp(s + i, name, m) != 0)
			continue;
		for (k = i + m; k < n && (isspace((unsigned char)s[k]) || s[k] == ':'); k++)
			;
		if (k + l <= n && strncasecmp(s + k, wert, l) == 0)
			return true;
	}
	return false;
}

/* Menü, das neben dem Bildschirm wartet, bis ein Tippen es hereinschiebt
 * (`position:fixed; right:0; transform:translate(100%)`): NetSurf verschiebt
 * nichts, es läge offen über der Seite. Es bleibt darum unsichtbar, bis eine
 * Regel die Verschiebung aufhebt. s0[0..n0): Text um den Wert s herum. */
static bool schublade; /* gibt es auf dieser Seite */
static char schublade_namen[400]; /* seine Klassen, sonst sein Element: „ .menu  #nav “; „*“: jedes */

/* Regel, deren Angaben bei `a` beginnen: `merken`, wen sie auswählt (immer nur
 * das letzte Glied); sonst: Wählt sie das Menü oder etwas, das eben aufging?
 * Was im Menü steht, bliebe sonst sichtbar, während es fort ist. */
static bool schublade_wahl(const char *a, const char *s0, bool merken)
{
	static const char *const AUF[] = { "open", "show", "active", "visible", "expand" };
	const char *e = a - 1, *b = e;
	bool da = false;
	if (a == s0)
		return true; /* `style` eines Elements */
	while (b > s0 && e - b < 1000 && strchr("{};/", b[-1]) == NULL)
		b--;
	while (b < e) {
		const char *k = memchr(b, ',', (size_t)(e - b)), *w, *g;
		size_t i;
		bool erstes = true;
		if (k == NULL)
			k = e;
		for (w = k; w > b && isspace((unsigned char)w[-1]); w--)
			;
		for (g = w; g > b && !isspace((unsigned char)g[-1]) && strchr(">+~", g[-1]) == NULL; g--)
			;
		while (g < w) {
			const char *z = g++;
			char wort[80];
			while (g < w && namenszeichen(*g))
				g++;
			if (*z == '.' || *z == '#' || (erstes && (*z == '[' || (namenszeichen(*z) && (g == w || (*g != '.' && *g != '#')))))) {
				const size_t n = strlen(schublade_namen);
				snprintf(wort, sizeof wort, " %.*s ", (int)(g - z), z);
				if (merken && strstr(schublade_namen, wort) == NULL && n + strlen(wort) < sizeof schublade_namen)
					strcpy(schublade_namen + n, wort);
				da |= strstr(schublade_namen, wort) != NULL;
				for (i = 0; i < sizeof AUF / sizeof AUF[0]; i++)
					da |= enthaelt(z, (size_t)(g - z), AUF[i]);
			}
			erstes = false;
		}
		b = k + 1;
	}
	if (merken && !da)
		strcpy(schublade_namen, "*");
	return da || schublade_namen[0] == '*';
}

/* `translate(-50%, …)` für Kästen in der Mitte (`left:50%`): Der Umbruch
 * schiebt um die halbe eigene Breite und Höhe (Bit 3 und 4 in
 * `outline-color`, ns_mittig in build.rs; Bit 0 bis 2: c/raster.c). Ebenso
 * um die ganze (`translateX(100%)`, Bit 5 bis 8: links, rechts, oben, unten;
 * Bit 9: um den ganzen Schirm; Bit 10 bis 17: Rest in Punkten + 128):
 * Schubladen und Sprunglinks warten so neben ihrem Platz. */
static bool mittig; /* gibt es auf dieser Seite */
/* Tailwind schreibt jede Richtung in eine eigene Klasse (`--tw-translate-x`);
 * angaben_ersetzen() reicht sie einzeln weiter. Damit sich beide nicht
 * verdrängen, steht die halbe Höhe dann in `background-attachment: fixed`. */
static bool mittig_y, ganz_y;
static const char TW[] = "--tw-translate-";

/* Verschiebung um mindestens die ganze eigene Grösse (±1, auch `calc(-100% -
 * 1rem)`) oder um den ganzen Schirm (2)? */
static int ganz_weg(const char *s, size_t n)
{
	double z;
	char ein[8];
	if (laenge(s, n, &z, ein, sizeof ein))
		return fabs(z) < 100 ? 0 : ein[0] == '%' ? (z > 0 ? 1 : -1) : strcasecmp(ein, "vw") == 0 || strcasecmp(ein, "vh") == 0 ? 2 : 0;
	if (n > 12 && strncasecmp(s, "calc(", 5) == 0)
		return enthaelt(s + 5, 7, "-100% -") ? -1 : enthaelt(s + 5, 6, "100% +") ? 1 : 0;
	return 0;
}

/* Macht `scale(0)`, `scaleX(0)` oder `scaleY(0)` den Kasten unsichtbar? */
static bool auf_null(const char *s, size_t n)
{
	size_t i, k;
	for (i = 0; i + 7 < n; i++) {
		if (strncasecmp(s + i, "scale", 5) != 0 || (s[i + 5] | 32) == 'z')
			continue;
		for (k = i + 5; k < n && s[k] != '('; k++)
			;
		for (k++; k < n && s[k] != ')';) {
			char *e;
			const double z = strtod(s + k, &e);
			if (e == s + k)
				break;
			if (z == 0)
				return true;
			for (k = (size_t)(e - s); k < n && (isspace((unsigned char)s[k]) || s[k] == ',' || s[k] == '%'); k++)
				;
		}
	}
	return false;
}

/* `order`: libcss kennt es nicht. `break-before` und `break-after` liest sonst
 * niemand: zwei Ziffern zur Basis 9 (ns_reihe() in layout_flex_kopie) */
static void reihenfolge(struct puffer *aus, const char *s, size_t n, bool wichtig)
{
	static const char *const Z[] = { "auto", "avoid", "always", "left", "right", "page", "column", "avoid-page", "avoid-column" };
	bool erste = true;
	char t[16], *e;
	long z;
	n = n < sizeof t ? n : sizeof t - 1;
	memcpy(t, s, n);
	t[n] = 0;
	z = strtol(t, &e, 10);
	if (e == t)
		return;
	z = z < -40 ? -40 : z > 40 ? 40 : z;
	if (z < 0)
		z += 81;
	dekl_s(aus, &erste, "break-before", Z[z / 9], wichtig);
	dekl_s(aus, &erste, "break-after", Z[z % 9], wichtig);
}

/* `calc(-50% - 16px)`: die halbe Grösse und ein Rest in Punkten (swr.de) */
static bool halb_und(const char *s, size_t n, int *px)
{
	char t[64], *e, *f;
	double z;
	if (n >= sizeof t || !beginnt(s, 0, n, "calc("))
		return false;
	n -= s[n - 1] == ')'; /* verschoben() trennt an der ersten Klammer */
	memcpy(t, s, n);
	t[n] = 0;
	if (strtod(t + 5, &e) != -50 || *e++ != '%')
		return false;
	e += strspn(e, " ");
	if (*e != '+' && *e != '-')
		return *e == 0;
	z = strtod(e + 1, &f) * (*e == '-' ? -1 : 1);
	if (strcasecmp(f, "rem") == 0 || strcasecmp(f, "em") == 0)
		z *= 16;
	else if (strcasecmp(f, "px") != 0)
		return false;
	*px = z < -127 ? -127 : z > 127 ? 127 : (int)z;
	return true;
}

static void verschoben(struct puffer *aus, const char *s, size_t n, bool wichtig, const char *ort, const char *s0, size_t n0, char achse)
{
	const char *a, *e, *rand = NULL;
	bool erste = true, null, halb[2] = { false, false };
	int weg = 0, rest[2] = { 0, 0 };
	while (n > 0 && isspace((unsigned char)s[n - 1])) /* vor !important */
		n--;
	null = gleich_wort(s, n, "none") || gleich_wort(s, n, "inherit") || gleich_wort(s, n, "initial") || gleich_wort(s, n, "unset");
	if (n > 11 && strncasecmp(s, "translate", 9) == 0 && s[n - 1] == ')') {
		const char art = (char)tolower((unsigned char)s[9]), *auf = memchr(s, '(', n);
		struct woerter w = { 0 };
		size_t k;
		if (auf != NULL)
			zerlegen(auf + 1, (size_t)((const char *)memchr(auf, ')', (size_t)(s + n - auf)) - auf) - 1, ',', &w);
		null = w.n > 0 && art != 'z';
		for (k = 0; art != 'z' && k < w.n && k < 2; k++) {
			double z;
			char ein[8];
			const int g = ganz_weg(w.w[k], w.l[k]);
			if (g != 0)
				weg |= g == 2 ? 0x200 : (g < 0 ? 0x20 : 0x40) << (k == 1 || art == 'y' ? 2 : 0);
			if (!laenge(w.w[k], w.l[k], &z, ein, sizeof ein)) {
				if (halb_und(w.w[k], w.l[k], &rest[k == 1 || art == 'y']))
					halb[k == 1 || art == 'y'] = true;
				null = false;
				continue;
			}
			if (null && ein[0] == '%' && fabs(z) >= 100)
				rand = k == 1 || art == 'y' ? (z > 0 ? "bottom" : "top") : z > 0 ? "right" : "left";
			if (ein[0] == '%' && z == -50)
				halb[k == 1 || art == 'y'] = true;
			null &= z == 0;
		}
	}
	if (auf_null(s, n)) {
		weg |= 0x200;
		null = false;
	} else if (n > 6 && strncasecmp(s, "scale", 5) == 0) {
		null = true; /* `scale(1)` holt ihn zurück */
	}
	if (weg != 0) {
		/* Eine Bewegung holt den Kasten herein; hier liefe sie nicht */
		regel_um(ort, s0, n0, &a, &e);
		if (steht(a, (size_t)(e - a), "animation", "") || steht(a, (size_t)(e - a), "animation-name", ""))
			null = true, halb[0] = halb[1] = false, rand = NULL;
	}
	if (achse != 'x' && mittig_y | (achse == 'y' && halb[1])) {
		dekl_s(aus, &erste, "background-attachment", achse == 'y' && halb[1] ? "fixed" : "scroll", wichtig);
		p_zeichen(aus, ';');
		erste = mittig_y = true;
	}
	if (achse == 'y') {
		ganz_y |= weg != 0;
		halb[1] = false;
		null &= ganz_y;
	}
	if (halb[0] || halb[1] || weg != 0 || (null && mittig)) {
		char farbe[8];
		mittig = true;
		snprintf(farbe, sizeof farbe, "#%06x", null ? 0u : (unsigned)(weg | (halb[0] ? 8 : 0) | (halb[1] ? 16 : 0) | (rest[0] != 0 ? (rest[0] + 128) << 10 : 0)));
		dekl_s(aus, &erste, "outline-color", farbe, wichtig);
		p_zeichen(aus, ';');
		erste = true;
	}
	if (rand == NULL && !(null && schublade))
		return;
	regel_um(ort, s0, n0, &a, &e);
	if (rand == NULL) {
		if (!steht(a, (size_t)(e - a), "visibility", "") && schublade_wahl(a, s0, false))
			dekl_s(aus, &erste, "visibility", "visible", wichtig);
		else
			return;
	} else if ((steht(a, (size_t)(e - a), "position", "fixed") &&
		    (steht(a, (size_t)(e - a), rand, "0") || steht(a, (size_t)(e - a), "inset", "0"))) ||
		   /* ein Menü über die ganze Höhe, in einem festen Kopf (focus.de) */
		   ((rand[0] == 'l' || rand[0] == 'r') && steht(a, (size_t)(e - a), "transition", "") &&
		    (steht(a, (size_t)(e - a), "height", "100vh") || steht(a, (size_t)(e - a), "height", "calc(100vh")))) {
		dekl_s(aus, &erste, "visibility", "hidden", wichtig);
		schublade = true;
		schublade_wahl(a, s0, true);
	} else {
		return;
	}
	p_zeichen(aus, ';');
}

/* `fill`, `stroke`, `stroke-width` … für `<svg>` in der Seite (c/svg.c):
 * libcss kennt sie nicht. Alle Angaben einer Regel stehen zusammen als Text in
 * `quotes`, das ebenso erbt und sonst nichts bewirkt. */
bool ns_css_svg;

static void svg_farben(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig, const char *s0)
{
	static char t[240];
	const char *a = name;
	bool erste = true;
	size_t l;
	while (a > s0 && name - a < 2000 && a[-1] != '{' && a[-1] != '}')
		a--;
	if (a != svg_regel)
		memcpy(t, "\"", 2);
	svg_regel = a;
	l = strlen(t);
	if (l + nn + n + 6 > sizeof t || memchr(s, '"', n) != NULL || memchr(s, '\\', n) != NULL)
		return;
	/* jedes Mal mit den vorigen Angaben der Regel: Die letzte gilt */
	n = l + (size_t)snprintf(t + l, sizeof t - l, "%.*s:%.*s;", (int)nn, name, (int)n, s);
	memcpy(t + n, "\"\"\"", 4);
	dekl_s(aus, &erste, "quotes", t, wichtig);
	t[n] = 0;
	ns_css_svg = true;
}

/* Deklaration `name: wert` (Wert s[0..n)) aus dem Text s0[0..n0) umschreiben;
 * false = nicht zuständig */
/* Schneidet diese Form alles weg? `polygon(0 0, 0 0, 0 0)`, `inset(50%)`,
 * `circle(0)`: so verschwinden Sprungverweise und zugeklappte Menüs. */
static bool form_leer(const char *s, size_t n)
{
	size_t k;
	if (n > 8 && (strncasecmp(s, "polygon(", 8) == 0 || strncasecmp(s, "circle(0", 8) == 0)) {
		for (k = 7; k < n && s[k] != ')' && strncasecmp(s + k, " at ", 4) != 0; k++)
			if (s[k] >= '1' && s[k] <= '9')
				return false;
		return k < n;
	}
	return gleich_wort(s, n, "inset(50%)") || gleich_wort(s, n, "inset(100%)");
}

/* K262: Kurzformen nach der Schreibrichtung und `inset`, die libcss nicht
 * kennt. Tailwind 4 setzt damit jeden seitlichen Abstand. */
static const struct {
	const char *kurz;
	const char *lang[4]; /* oben, rechts, unten, links bzw. Anfang, Ende */
	bool ganz;	     /* jeder Seite der ganze Wert */
} SEITEN[] = {
	{ "inset", { "top", "right", "bottom", "left" }, false },
	{ "inset-inline", { "left", "right" }, false },
	{ "inset-block", { "top", "bottom" }, false },
	{ "margin-inline", { "margin-left", "margin-right" }, false },
	{ "margin-block", { "margin-top", "margin-bottom" }, false },
	{ "padding-inline", { "padding-left", "padding-right" }, false },
	{ "padding-block", { "padding-top", "padding-bottom" }, false },
	{ "border-inline", { "border-left", "border-right" }, true },
	{ "border-block", { "border-top", "border-bottom" }, true },
	{ "border-inline-width", { "border-left-width", "border-right-width" }, false },
	{ "border-block-width", { "border-top-width", "border-bottom-width" }, false },
	{ "border-inline-style", { "border-left-style", "border-right-style" }, false },
	{ "border-block-style", { "border-top-style", "border-bottom-style" }, false },
	{ "border-inline-color", { "border-left-color", "border-right-color" }, false },
	{ "border-block-color", { "border-top-color", "border-bottom-color" }, false },
	{ "border-start-start-radius", { "border-top-left-radius" }, true },
	{ "border-start-end-radius", { "border-top-right-radius" }, true },
	{ "border-end-start-radius", { "border-bottom-left-radius" }, true },
	{ "border-end-end-radius", { "border-bottom-right-radius" }, true },
};

static bool seiten(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, bool wichtig)
{
	struct puffer p = { 0 }, w = { 0 };
	const char *wort[4];
	const char *const svg = svg_regel;
	const bool g = genau;
	size_t lang[4], k, i, anzahl = 0, namen = 0;
	if (nn < 5 || (name[0] | 32) == 'w')
		return false;
	for (k = 0; k < sizeof SEITEN / sizeof SEITEN[0] && !gleich_wort(name, nn, SEITEN[k].kurz); k++)
		;
	if (k == sizeof SEITEN / sizeof SEITEN[0])
		return false;
	while (namen < 4 && SEITEN[k].lang[namen] != NULL)
		namen++;
	for (i = 0; i < n && !SEITEN[k].ganz; ) {
		size_t tiefe = 0, ab;
		while (i < n && isspace((unsigned char)s[i]))
			i++;
		for (ab = i; i < n && (tiefe > 0 || !isspace((unsigned char)s[i])); i++)
			tiefe += s[i] == '(' ? 1 : s[i] == ')' && tiefe > 0 ? -1 : 0;
		if (i == ab)
			break;
		if (anzahl == namen)
			return true; /* zu viele: ungültig */
		wort[anzahl] = s + ab;
		lang[anzahl++] = i - ab;
	}
	if (SEITEN[k].ganz) {
		wort[0] = s;
		lang[0] = n;
		anzahl = 1;
	}
	if (anzahl == 0)
		return true;
	for (i = 0; i < namen; i++) {
		/* 1, 2, 3 oder 4 Angaben wie bei `margin` */
		const size_t v = i < anzahl ? i : i == 3 && anzahl > 1 ? 1 : 0;
		if (i > 0)
			p_zeichen(&p, ';');
		p_text(&p, SEITEN[k].lang[i], strlen(SEITEN[k].lang[i]));
		p_zeichen(&p, ':');
		p_text(&p, wort[v], lang[v]);
		if (wichtig)
			p_text(&p, "!important", 10);
	}
	umschreiben(&w, p.d ? p.d : "", p.n);
	p_text(aus, w.d ? w.d : "", w.n);
	free(p.d);
	free(w.d);
	svg_regel = svg;
	genau = g;
	logisch_umbenannt++;
	return true;
}

/* K262: `fit-content`, `max-content`, `min-content`: 1, 2, 3; 0: keines */
static int nach_inhalt(const char *s, size_t n)
{
	size_t k;
	if (n > 5 && strncasecmp(s, "-moz-", 5) == 0)
		s += 5, n -= 5;
	else if (n > 8 && strncasecmp(s, "-webkit-", 8) == 0)
		s += 8, n -= 8;
	k = n > 4 ? n : 0;
	return gleich_wort(s, k, "fit-content") || (n > 12 && strncasecmp(s, "fit-content(", 12) == 0) ? 1 :
	       gleich_wort(s, k, "max-content") ? 2 : gleich_wort(s, k, "min-content") ? 3 : 0;
}

static bool y3_deklaration(struct puffer *aus, const char *name, size_t nn, const char *s, size_t n, const char *s0, size_t n0)
{
	size_t k, m = n;
	bool wichtig = false, erste = true;
	/* !important abtrennen */
	while (m > 0 && isspace((unsigned char)s[0])) {
		s++;
		m--;
	}
	while (m > 0 && isspace((unsigned char)s[m - 1]))
		m--;
	if (m >= 10 && strncasecmp(s + m - 9, "important", 9) == 0) {
		size_t b = m - 9;
		while (b > 0 && isspace((unsigned char)s[b - 1]))
			b--;
		if (b > 0 && s[b - 1] == '!') {
			wichtig = true;
			m = b - 1;
			while (m > 0 && isspace((unsigned char)s[m - 1]))
				m--;
		}
	}
	/* aus einer Regel für `::placeholder` (ebnen): Nur ob er zu sehen ist,
	 * merkt sich das Feld, für ns_platzhalter (c/formular.c) */
	if (nn > 3 && strncmp(name, "ns-", 3) == 0) {
		const bool farbe = gleich_wort(name + 3, nn - 3, "color");
		if (farbe || gleich_wort(name + 3, nn - 3, "opacity"))
			dekl_s(aus, &erste, "column-span",
			       (farbe ? gleich_wort(s, m, "transparent") : m > 0 && strtod(s, NULL) == 0) ? "all" : "none", wichtig);
		return true;
	}
	/* Eine Animation blendet es ein: Hier gibt es keine, es ist gleich da */
	if (gleich_wort(name, nn, "opacity") && m > 0 && strtod(s, NULL) == 0) {
		const char *a, *e;
		regel_um(s, s0, n0, &a, &e);
		if (enthaelt(a, (size_t)(e - a), "animation"))
			return true;
	}
	if (gleich_wort(name, nn, "visibility") && gleich_wort(s, m, "hidden") && (erscheint_beim_rollen(s, s0, n0) || ganze_seite(s, s0, n0)))
		return true;
	if (((gleich_wort(name, nn, "opacity") && gleich_wort(s, m, "0")) || (gleich_wort(name, nn, "display") && gleich_wort(s, m, "none"))) &&
	    ganze_seite(s, s0, n0))
		return true;
	/* … oder blendet es für immer aus (ausblender_merken) */
	if (ausblender[0] != '\0' && (gleich_wort(name, nn, "animation") || gleich_wort(name, nn, "animation-name"))) {
		const char *a, *e;
		size_t w = 0;
		regel_um(s, s0, n0, &a, &e);
		for (k = 0; k <= m; k++) {
			if (k < m && !isspace((unsigned char)s[k]) && s[k] != ',')
				continue;
			if (wort_in(ausblender, s + w, k - w) && (enthaelt(a, (size_t)(e - a), "forwards") || enthaelt(a, (size_t)(e - a), "both")) &&
			    !enthaelt(a, (size_t)(e - a), "infinite") && !enthaelt(a, (size_t)(e - a), "reverse") &&
			    !enthaelt(a, (size_t)(e - a), "animation-timeline")) {
				dekl_s(aus, &erste, "visibility", "hidden", true);
				return true;
			}
			w = k + 1;
		}
	}
	/* (`clip` gilt nur für freie Kästen, und fast nur die verstecken so) */
	if (gleich_wort(name, nn, "clip-path") && form_leer(s, m)) {
		dekl_s(aus, &erste, "clip", "rect(0,0,0,0)", wichtig);
		return true;
	}
	/* Auswahl mit eigenem Pfeil (ns_auswahl_pfeil in c/formular.c) */
	if ((gleich_wort(name, nn, "appearance") || gleich_wort(name, nn, "-webkit-appearance")) && gleich_wort(s, m, "none")) {
		dekl_s(aus, &erste, "widows", "1", wichtig);
		return true;
	}
	/* von `auto` unterscheidbar (ns_inhalt_min in c/raster.c) */
	if (gleich_wort(name, nn, "min-width") && m > 0 && s[0] == '0' && strtod(s, NULL) == 0) {
		dekl_s(aus, &erste, "min-width", ".01px", wichtig);
		return true;
	}
	if (seiten(aus, name, nn, s, m, wichtig))
		return true;
	if ((gleich_wort(name, nn, "width") || gleich_wort(name, nn, "inline-size")) && nach_inhalt(s, m) != 0) {
		/* (ns_breite_art, ns_raster.h) */
		static const char *const W[] = { "2000001px", "2000002px", "2000003px" };
		dekl_s(aus, &erste, "width", W[nach_inhalt(s, m) - 1], wichtig);
		return true;
	}
	if ((gleich_wort(name, nn, "height") || gleich_wort(name, nn, "block-size")) && nach_inhalt(s, m) != 0) {
		dekl_s(aus, &erste, "height", "auto", wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "gap") || gleich_wort(name, nn, "grid-gap")) {
		abstand(aus, 'g', s, m, wichtig);
		return true;
	}
	if (nn > 6 && strncasecmp(name + nn - 4, "-gap", 4) == 0) {
		abstand(aus, enthaelt(name, nn, "row") ? 'r' : 'c', s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "order")) {
		reihenfolge(aus, s, m, wichtig);
		return true;
	}
	for (k = 0; k < sizeof HILFE / sizeof HILFE[0]; k++)
		if (gleich_wort(name, nn, HILFE[k])) {
			y3_verworfen++;
			return true;
		}
	if (gleich_wort(name, nn, "fill") || (nn >= 6 && strncasecmp(name, "stroke", 6) == 0)) {
		svg_farben(aus, name, nn, s, m, wichtig, s0);
		return true;
	}
	if (gleich_wort(name, nn, "border-radius")) {
		radius(aus, s, m, wichtig);
		return true;
	}
	/* `all: unset` nimmt vor allem Knöpfen und Feldern das Aussehen aus
	 * res/default.css. `display` bleibt: Ein Knopf ist auch so ein Kasten. */
	if (gleich_wort(name, nn, "all")) {
		static const char *const WEG[][2] = {
			{ "background", "transparent none" }, { "border", "0 none" }, { "margin", "0" }, { "padding", "0" },
			{ "width", "auto" }, { "height", "auto" }, { "overflow", "visible" }, { "box-sizing", "content-box" },
			{ "text-decoration", "none" }, { "color", "inherit" }, { "font", "inherit" }, { "text-align", "inherit" },
		};
		if (gleich_wort(s, m, "unset") || gleich_wort(s, m, "initial")) {
			const char *a, *e;
			regel_um(s, s0, n0, &a, &e);
			for (e = a -= a > s0; a > s0 && strchr("{};", a[-1]) == NULL; a--)
				;
			/* für alles: Bilder behalten ihre Masse (`width="…"`) */
			for (k = 0; k < sizeof WEG / sizeof WEG[0]; k++)
				if ((k != 4 && k != 5) || memchr(a, '*', (size_t)(e - a)) == NULL)
					dekl_s(aus, &erste, WEG[k][0], WEG[k][1], wichtig);
		}
		return true;
	}
	if (nn > 14 && nn < 30 && strncasecmp(name, "border-", 7) == 0 && strncasecmp(name + nn - 7, "-radius", 7) == 0 &&
	    (enthaelt(name, nn, "top") || enthaelt(name, nn, "bottom"))) {
		radius_ecke(aus, name, nn, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "background") || gleich_wort(name, nn, "background-image")) {
		/* Eine Lage daraus kommt noch einmal hierher, öfter nicht. Mitten in
		 * einer Regel mit `fill` geht deren Text danach weiter. */
		static uint8_t tiefe;
		const char *regel = svg_regel;
		bool da = false;
		struct woerter w = { 0 };
		zerlegen(s, m, ' ', &w);
		for (k = 0; k < w.n; k++)
			if (gleich_wort(w.w[k], w.l[k], "fixed") || gleich_wort(w.w[k], w.l[k], "scroll") || gleich_wort(w.w[k], w.l[k], "local")) {
				struct puffer p = { 0 };
				p_text(&p, s, (size_t)(w.w[k] - s));
				p_text(&p, w.w[k] + w.l[k], (size_t)(s + m - w.w[k]) - w.l[k]);
				if (!p.fehler && !y3_deklaration(aus, name, nn, p.d, p.n, p.d, p.n))
					dekl(aus, &erste, "background", p.d, p.n, wichtig);
				free(p.d);
				return true;
			}
		if (tiefe < 2) {
			tiefe++;
			da = hintergrund(aus, nn, s, m, wichtig, s0, n0);
			tiefe--;
		}
		svg_regel = regel;
		return da;
	}
	if (enthaelt(name, nn, "background-size")) {
		bildgroesse(aus, &erste, s, m, wichtig);
		return true;
	}
	/* Schrift aus einem Verlauf: in ihrer gewöhnlichen Farbe */
	if (enthaelt(name, nn, "background-clip")) {
		if (enthaelt(s, m, "text"))
			dekl_s(aus, &erste, "background-color", "transparent", true);
		return true;
	}
	if (enthaelt(name, nn, "mask")) {
		maske(aus, name, nn, s, m, wichtig, s0, n0);
		return true;
	}
	/* `content: "→" / "Text zum Vorlesen"` */
	if (gleich_wort(name, nn, "content")) {
		size_t i = 0, j;
		while (i < m && s[i] != '/')
			i = s[i] == '(' ? klammer_ende(s, m, i + 1) : (j = ueberspringen(s, m, i)) != i ? j : i + 1;
		if (i >= m)
			return false;
		dekl(aus, &erste, "content", s, i, wichtig);
		return true;
	}
	/* NetSurf liest nur z-index unter null; darüber liegt das Seitenverhältnis (Höhe in Tausendsteln der
	 * Breite, ns_verhaeltnis() in c/raster.c) */
	if (gleich_wort(name, nn, "z-index")) {
		struct puffer r = { 0 };
		const char *a, *e;
		char t[16];
		bool ja;
		/* Aus dem Bild geschoben („Zum Inhalt springen“): NetSurf verschiebt
		 * nichts, zuoberst verdeckte es den Kopf der Seite */
		regel_um(s, s0, n0, &a, &e);
		if (enthaelt(a, (size_t)(e - a), "translateY(-1") || enthaelt(a, (size_t)(e - a), "translateY(-2"))
			return true;
		if (rechnung(s, 0, m) == 5 && calc_rechnen(s + 5, m - 6, &r)) {
			s = r.d;
			m = r.n;
		}
		ja = memchr(s, '-', m) == NULL;
		if (ja) {
			for (k = 0; k < m && !isdigit((unsigned char)s[k]); k++)
				;
			/* 1: `auto` (Vorgabe von libcss), sonst Ebene + 2 (ns_ebene() in c/raster.c) */
			long z = k < m ? strtol(s + k, NULL, 10) : -1;
			snprintf(t, sizeof t, "%ld", (z < 2000000 ? z : 2000000) + 2);
			dekl_s(aus, &erste, "stroke-opacity", t, wichtig);
		}
		free(r.d);
		return ja;
	}
	/* beide vererben sich (ns_verdeckt() in c/raster.c) */
	if (gleich_wort(name, nn, "pointer-events")) {
		dekl_s(aus, &erste, "fill-opacity", gleich_wort(s, m, "none") ? "0" : "1", wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "aspect-ratio")) {
		char t[48], *e;
		double b, h = 1;
		if (enthaelt(s, m, "var(")) /* nicht ersetzt: ungültig */
			return true;
		for (k = 0; k < m && !isdigit((unsigned char)s[k]) && s[k] != '.'; k++)
			;
		m = m - k < sizeof t ? m - k : sizeof t - 1;
		memcpy(t, s + k, m);
		t[m] = 0;
		b = strtod(t, &e);
		while (isspace((unsigned char)*e))
			e++;
		if (*e == '/')
			h = strtod(e + 1, NULL);
		h = b > 0 ? 1000 * h / b : 0;
		snprintf(t, sizeof t, h >= 1 && h < 90000 ? "%ld" : "auto", 1900000 + lround(h < 90000 ? h : 0));
		dekl_s(aus, &erste, "z-index", t, wichtig);
		return true;
	}
	/* `flex: 0 0 50%`: Die zweite Null hielt libcss für eine Länge und
	 * verwarf dann alles */
	if (gleich_wort(name, nn, "flex")) {
		struct woerter w;
		const char *basis = "0px";
		size_t basis_n = 3, zahlen = 0;
		double z;
		char e[8], t[48];
		zerlegen(s, m, ' ', &w);
		if (w.n < 2)
			return false;
		for (k = 0; k < w.n; k++) {
			genau = true;
			const bool gut = mass(w.w[k], w.l[k], &z, e, sizeof e);
			genau = false;
			if (gut && e[0] == 0 && zahlen < 2) {
				dekl(aus, &erste, zahlen++ > 0 ? "flex-shrink" : "flex-grow", w.w[k], w.l[k], wichtig);
				continue;
			}
			basis = w.w[k];
			basis_n = w.l[k];
			if (gut && fabs(z) < 3e6) {
				basis_n = (size_t)snprintf(t, sizeof t, "%.6f%s", z, e[0] != 0 ? e : "px");
				basis = t;
			}
		}
		if (zahlen < 2)
			dekl_s(aus, &erste, "flex-shrink", "1", wichtig);
		dekl(aus, &erste, "flex-basis", basis, basis_n, wichtig);
		return true;
	}
	/* `filter: invert()`: Im dunklen Design machen Seiten so aus schwarzen
	 * Zeichen weisse. Vererbt wie die Wirkung, gezeichnet in der Kopie von
	 * framebuffer.c (umkehren). Ein farbiger Schein (`::before` mit
	 * `blur(120px)`) wäre eine harte Fläche hinter der Schrift: besser keiner */
	if (gleich_wort(name, nn, "filter")) {
		double z = 0;
		for (k = 0; k + 7 < m; k++)
			if (strncasecmp(s + k, "blur(", 5) == 0 && strtod(s + k + 5, NULL) >= 24) {
				const char *a, *e;
				regel_um(s, s0, n0, &a, &e);
				if (enthaelt(a, (size_t)(e - a), "content:"))
					dekl_s(aus, &erste, "visibility", "hidden", wichtig);
			} else if (strncasecmp(s + k, "invert(", 7) == 0) {
				char *e;
				z = s[k + 7] == ')' ? 1 : strtod(s + k + 7, &e);
				z = s[k + 7] != ')' && *e == '%' ? z / 100 : z;
			}
		dekl_s(aus, &erste, "widows", z > .5 ? "99" : "2", wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "color") && (enthaelt(s, m, "transparent") || gleich_wort(s, m, "#0000")))
		return true;
	if (gleich_wort(name, nn, "scale")) {
		char t[48];
		if (m < sizeof t - 8) {
			snprintf(t, sizeof t, "scale(%.*s)", (int)m, s);
			verschoben(aus, t, strlen(t), wichtig, s, s0, n0, 0);
		}
		return true;
	}
	if (nn == 4 && memcmp(name, "-w-", 3) == 0) {
		char t[96];
		struct puffer r = { 0 };
		/* `calc(calc(1/2 * 100%) * -1)` */
		if (rechnung(s, 0, m) > 0 && calc_rechnen(s, m, &r) && !r.fehler)
			m = r.n;
		if (m < sizeof t - 16) {
			snprintf(t, sizeof t, "translate%c(%.*s)", name[3] - 32, (int)m, r.n > 0 ? r.d : s);
			verschoben(aus, t, strlen(t), wichtig, s, s0, n0, name[3]);
		}
		free(r.d);
		return true;
	}
	/* `translate: -100% 0` ist dasselbe wie `transform: translate(-100%, 0)` */
	if (gleich_wort(name, nn, "translate")) {
		struct woerter w = { 0 };
		char t[96];
		zerlegen(s, m, ' ', &w);
		if (w.n > 0 && w.n < 4 && m < sizeof t - 16 && !gleich_wort(s, m, "none")) {
			snprintf(t, sizeof t, "translate(%.*s%s%.*s)", (int)w.l[0], w.w[0], w.n > 1 ? "," : "", w.n > 1 ? (int)w.l[1] : 0, w.n > 1 ? w.w[1] : "");
			verschoben(aus, t, strlen(t), wichtig, s, s0, n0, 0);
		} else if (gleich_wort(s, m, "none")) {
			verschoben(aus, s, m, wichtig, s, s0, n0, 0);
		}
		return false;
	}
	if (gleich_wort(name, nn, "transform")) {
		const char *a, *e;
		regel_um(s, s0, n0, &a, &e);
		for (a -= a > s0; a > s0 && isspace((unsigned char)a[-1]); a--)
			;
		/* `.logo svg { transform: scale(.75) }`: Die Zeichnung ist kleiner */
		if (a - s0 > 3 && strncasecmp(a - 3, "svg", 3) == 0 && !namenszeichen(a[-4]) && strchr(".#-", a[-4]) == NULL &&
		    ((m > 6 && strncasecmp(s, "scale(", 6) == 0) || gleich_wort(s, m, "none"))) {
			svg_farben(aus, name, nn, s, m, wichtig, s0);
			p_zeichen(aus, ';');
		}
		verschoben(aus, s, m, wichtig, s, s0, n0, 0);
		return false; /* bleibt als Lücke gezählt (c/css_luecken.c) */
	}
	/* `overflow: hidden auto` und `clip`: verwarf libcss */
	if (nn >= 8 && strncasecmp(name, "overflow", 8) == 0 && (nn == 8 || nn == 10)) {
		struct woerter w;
		zerlegen(s, m, ' ', &w);
		for (k = 0; k < w.n && k < 2; k++) {
			const bool clip = gleich_wort(w.w[k], w.l[k], "clip");
			dekl(aus, &erste, w.n == 1 ? (nn == 8 ? "overflow" : (name[9] | 32) == 'x' ? "overflow-x" : "overflow-y") : k == 0 ? "overflow-x" : "overflow-y",
			     clip ? "hidden" : w.w[k], clip ? 6 : w.l[k], wichtig);
		}
		return w.n > 0;
	}
	/* gezeichnet in der Kopie von redraw.c */
	if (gleich_wort(name, nn, "text-overflow")) {
		dekl_s(aus, &erste, "unicode-bidi", enthaelt(s, m, "ellipsis") ? "embed" : "normal", wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "box-shadow")) {
		schatten(aus, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "display")) {
		struct woerter w;
		zerlegen(s, m, ' ', &w);
		/* libcss kennt `contents` nicht, `run-in` nutzt niemand
		 * (box_construct_kopie in build.rs) */
		if (w.n == 1 && gleich_wort(w.w[0], w.l[0], "contents")) {
			dekl_s(aus, &erste, "display", "run-in", wichtig);
			return true;
		}
		if (w.n == 1 && (gleich_wort(w.w[0], w.l[0], "grid") || gleich_wort(w.w[0], w.l[0], "inline-grid") ||
				 gleich_wort(w.w[0], w.l[0], "flex") || gleich_wort(w.w[0], w.l[0], "inline-flex"))) {
			dekl_s(aus, &erste, "display", w.l[0] == 4 ? "flex" : "inline-flex", wichtig);
			dekl_s(aus, &erste, "table-layout", enthaelt(w.w[0], w.l[0], "grid") ? "fixed" : "auto", wichtig);
			return true;
		}
		return false;
	}
	if (gleich_wort(name, nn, "grid-template-columns")) {
		spalten(aus, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "grid-template-rows")) {
		/* Welche Zeile nimmt, was übrig ist (`auto auto 1fr`)? Keine oder
		 * mehrere: alle gleich viel (raster.c, ns_zeile_fr) */
		static const char *const FR[] = { "auto", "avoid", "avoid-page", "auto", "avoid-column" };
		struct woerter w;
		size_t k, j, z = 0, fr = 0, zahl = 0;
		zerlegen(s, m, ' ', &w);
		for (k = 0; k < w.n; k++) {
			if (w.l[k] == 0 || w.w[k][0] == '[')
				continue;
			z++;
			for (j = 1; j + 1 < w.l[k]; j++) {
				if ((w.w[k][j] | 32) == 'f' && (w.w[k][j + 1] | 32) == 'r' && isdigit((unsigned char)w.w[k][j - 1])) {
					fr = z;
					zahl += beginnt(w.w[k], 0, w.l[k], "repeat(") ? 2 : 1;
					break;
				}
			}
		}
		k = zahl != 1 ? 0 : fr == z && z > 1 ? 4 : fr < 4 ? fr : 0;
		dekl_s(aus, &erste, "break-inside", FR[k], wichtig);
		if (k == 3) { /* (daran hängen sonst runde Ecken, c/ecken.c) */
			const char *a, *e;
			regel_um(s, s0, n0, &a, &e);
			if (!enthaelt(a, (size_t)(e - a), "-radius"))
				dekl_s(aus, &erste, "page-break-before", "right", wichtig);
		}
		return true;
	}
	if (gleich_wort(name, nn, "grid-column") || gleich_wort(name, nn, "grid-column-start") || gleich_wort(name, nn, "grid-column-end") ||
	    gleich_wort(name, nn, "grid-row") || gleich_wort(name, nn, "grid-row-start") || gleich_wort(name, nn, "grid-row-end") ||
	    gleich_wort(name, nn, "grid-area")) {
		lage(aus, name, nn, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "grid-auto-flow")) {
		dekl_s(aus, &erste, "column-fill", enthaelt(s, m, "column") ? "auto" : "balance", wichtig);
		return true;
	}
	if ((nn > 6 && strncasecmp(name, "align-", 6) == 0) || (nn > 8 && strncasecmp(name, "justify-", 8) == 0) ||
	    (nn > 6 && strncasecmp(name, "place-", 6) == 0)) {
		ausrichten(aus, name, nn, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "grid-template-areas")) {
		bereiche(aus, s, m, wichtig);
		return true;
	}
	if (gleich_wort(name, nn, "grid-template") || gleich_wort(name, nn, "grid")) {
		const char *schraeg = memchr(s, '/', m);
		bereiche(aus, s, schraeg != NULL ? (size_t)(schraeg - s) : m, wichtig);
		if (schraeg != NULL) {
			p_zeichen(aus, ';');
			spalten(aus, schraeg + 1, (size_t)(s + m - schraeg - 1), wichtig);
		}
		return true;
	}
	return false;
}

/* ---------------------------------------------- Regeln einebnen
 *
 * libcss kennt keine Regel in einer Regel und in `@media` keine weiteren
 * Blöcke, überliest `@layer`, `@supports` und `@container` samt Inhalt und
 * verwirft eine Selektorliste, sobald es einen ihrer Selektoren nicht kennt.
 * Der Text wird darum flach (`@media … {Selektor{…}}`): Verschachteltes und
 * `:is()` ausgeschrieben, Abfragen verknüpft, Unbekanntes weg. */

#define EBENEN 24
#define SEL_MAX 6000 /* Byte je ausgeschriebener Selektorliste */

struct ebenen {
	struct puffer p; /* Selektoren und Abfragen der offenen Blöcke */
	struct ebene {
		uint32_t ab; /* p.n vor dem Block */
		uint32_t sel, sel_n, med, med_n; /* in p; n = 0: keiner */
		uint8_t rang; /* Schicht, 0: keine */
		bool weg, platz; /* platz: nur für `::placeholder` */
	} e[EBENEN];
	uint32_t n, tiefer; /* offene Blöcke; weitere, die niemand braucht */
	bool regel, medium; /* offen in der Ausgabe */
	uint8_t rang; /* zuletzt ausgegeben */
};

static void trimmen(const char **s, size_t *n)
{
	while (*n > 0 && isspace((unsigned char)**s)) {
		(*s)++;
		(*n)--;
	}
	while (*n > 0 && isspace((unsigned char)(*s)[*n - 1]))
		(*n)--;
}

/* Ende des Teils einer Liste ab `i`: Komma ausserhalb von Klammern oder n */
static size_t teil_ende(const char *s, size_t n, size_t i)
{
	size_t tiefe = 0, j;
	while (i < n) {
		if ((j = ueberspringen(s, n, i)) != i) {
			i = j;
			continue;
		}
		if (s[i] == '(' || s[i] == '[')
			tiefe++;
		else if ((s[i] == ')' || s[i] == ']') && tiefe > 0)
			tiefe--;
		else if (s[i] == ',' && tiefe == 0)
			return i;
		i++;
	}
	return n;
}

/* Ende des einfachen Selektors bei `i`: `.a`, `#b`, `[c=d]`, `:e(f)`, `g` */
SCHNELL static size_t einfach_ende(const char *s, size_t n, size_t i)
{
	size_t a = i, j;
	if (s[i] == '[') {
		for (i++; i < n && s[i] != ']'; i = (j = ueberspringen(s, n, i)) != i ? j : i + 1)
			;
		return i < n ? i + 1 : n;
	}
	if (strchr(":.#*", s[i]) != NULL)
		i++;
	if (s[a] == ':' && i < n && s[i] == ':')
		i++;
	while (i < n && (s[i] == '\\' || namenszeichen(s[i])))
		i = s[i] == '\\' ? ueberspringen(s, n, i) + (i + 1 >= n) : i + 1;
	if (i < n && s[i] == '(' && s[a] == ':') {
		i = klammer_ende(s, n, i + 1);
		return i < n ? i + 1 : n;
	}
	return i > a ? i : a + 1;
}

static bool kombinator(char c)
{
	return isspace((unsigned char)c) || c == '>' || c == '+' || c == '~';
}

/* Beginn der letzten Gruppe („c.d“ in „a > b c.d“) */
static size_t letzte_gruppe(const char *s, size_t n)
{
	size_t i = 0, ab = 0;
	while (i < n)
		if (kombinator(s[i]))
			ab = ++i;
		else
			i = einfach_ende(s, n, i);
	return ab;
}

/* „is“ in „:is(“ bei `i`? Stelle nach der Klammer, sonst 0 */
static size_t auswahl(const char *s, size_t n, size_t i)
{
	size_t e = i < n && s[i] == ':' ? name_ende(s, n, i + 1) : n;
	return e < n && s[e] == '(' && wort_in("is where matches any -webkit-any -moz-any", s + i + 1, e - i - 1) ? e + 1 : 0;
}

/* was libcss kennt */
static const char PSEUDO[] = "first-child link visited hover active focus lang first root nth-child nth-last-child nth-of-type "
			     "nth-last-of-type last-child first-of-type last-of-type only-child only-of-type empty target enabled "
			     "disabled checked not first-line first-letter before after";

/* So viele Zeichen dürfen die Selektoren eines Texts ausgeschrieben kosten */
static size_t sel_rest;

/* Die Regel gilt nur `::placeholder`: selektoren() gibt die Felder selbst aus */
static bool platzhalter;

static bool nur_platzhalter(const char *s, size_t n)
{
	size_t i, j;
	for (i = 0; i < n; i = j + 1) {
		j = teil_ende(s, n, i);
		if (!enthaelt(s + i, j - i, "::placeholder") && !enthaelt(s + i, j - i, "::-webkit-input-placeholder"))
			return false;
	}
	return n > 0;
}

static void einzeln(struct puffer *aus, const char *s, size_t n, int tiefe);

/* s[0..a) + b + s[c..n) */
static void ersetzt(struct puffer *aus, const char *s, size_t n, size_t a, const char *b, size_t bn, size_t c, int tiefe)
{
	struct puffer t = { 0 };
	p_text(&t, s, a);
	p_text(&t, b, bn);
	p_text(&t, s + c, n - c);
	if (!t.fehler)
		einzeln(aus, t.d, t.n, tiefe + 1);
	free(t.d);
}

/* `:not(…)` in s[a..e), innen ab `k`: libcss kann darin nur einen einfachen
 * Selektor. true: ist einer; sonst ist alles ausgegeben */
static bool nicht(struct puffer *aus, const char *s, size_t n, size_t a, size_t k, size_t e, int tiefe)
{
	const size_t zu = e - 1;
	struct puffer t = { 0 };
	size_t i, j, m, z;
	bool einer = true;
	for (i = k; i < zu; i = j + 1) {
		const char *r = s + i;
		j = teil_ende(s, zu, i);
		m = j - i;
		trimmen(&r, &m);
		if (m == 0)
			continue;
		einer &= i == k && j == zu;
		if ((z = auswahl(r, m, 0)) != 0 && klammer_ende(r, m, z) == m - 1) {
			/* :not(:is(a, b)) */
			size_t von = (size_t)(r - s);
			struct puffer u = { 0 };
			p_text(&u, s, von);
			p_text(&u, r + z, m - 1 - z);
			p_text(&u, s + von + m, n - von - m);
			if (!u.fehler)
				einzeln(aus, u.d, u.n, tiefe + 1);
			free(u.d);
			free(t.d);
			return false;
		}
		z = einfach_ende(r, m, 0);
		if (r[0] == ':' && !wort_in(PSEUDO, r + 1, name_ende(r, m, 1) - 1)) {
			einer = false; /* trifft nie zu */
			continue;
		}
		if (z < m && letzte_gruppe(r, m) == 0) {
			/* :not(.a.b): nicht .a oder nicht .b */
			for (size_t p = 0; p < m; p = z) {
				struct puffer u = { 0 };
				z = einfach_ende(r, m, p);
				p_text(&u, t.d ? t.d : "", t.n);
				p_text(&u, ":not(", 5);
				p_text(&u, r + p, z - p);
				p_zeichen(&u, ')');
				if (j < zu) {
					p_text(&u, ":not(", 5);
					p_text(&u, s + j + 1, zu - j);
				}
				if (!u.fehler)
					ersetzt(aus, s, n, a, u.d, u.n, e, tiefe);
				free(u.d);
			}
			free(t.d);
			return false;
		}
		if (z < m) {
			einer = false; /* mit Vorfahren: gilt als nicht zutreffend */
			continue;
		}
		p_text(&t, ":not(", 5);
		p_text(&t, r, m);
		p_zeichen(&t, ')');
	}
	if (!einer && !t.fehler)
		ersetzt(aus, s, n, a, t.d ? t.d : "", t.n, e, tiefe);
	free(t.d);
	return einer;
}

/* Einen Selektor ohne `&` ausgeben, `:is()` ausgeschrieben; nichts, wenn
 * libcss ihn nicht versteht */
static void einzeln(struct puffer *aus, const char *s, size_t n, int tiefe)
{
	size_t i = 0, e, k, gruppe = 0;
	trimmen(&s, &n);
	if (n > sel_rest)
		aus->fehler = true;
	if (aus->fehler)
		return;
	sel_rest -= n;
	if (n == 0 || n > 1000 || tiefe > 12 || aus->n > SEL_MAX)
		return;
	for (; i < n; i = e) {
		if (kombinator(s[i])) {
			gruppe = e = i + 1;
			continue;
		}
		e = einfach_ende(s, n, i);
		if (s[i] != ':') {
			if (!(namenszeichen(s[i]) || strchr(".#[*\\|", s[i]) != NULL))
				return;
			continue;
		}
		k = auswahl(s, n, i);
		if (k > 0) {
			size_t j, m, zu = e - 1;
			if (s[zu] != ')')
				return;
			/* `*:where(:not(html, img, svg …)) { all: unset }`: eine Rücksetzung
			 * für alles. Sie wiegt nichts; `:not()` wöge mehr als jede Klasse. */
			if ((i == 0 || (i == 1 && s[0] == '*')) && beginnt(s, 0, n, i == 0 ? ":where(:not(" : "*:where(:not(") && enthaelt(s + k, zu - k, "svg")) {
				ersetzt(aus, s, n, 0, "*", 1, e, tiefe);
				return;
			}
			for (; k < zu; k = j + 1) {
				const char *r = s + k;
				struct puffer t = { 0 };
				size_t l, typ;
				j = teil_ende(s, zu, k);
				m = j - k;
				trimmen(&r, &m);
				/* „X:is(V R)“ → „V XR“; der Elementname zuerst */
				l = letzte_gruppe(r, m);
				typ = l < m && r[l] == '*' ? 1 : name_ende(r + l, m - l, 0);
				if (m == 0 || (typ > 0 && i > gruppe && (namenszeichen(s[gruppe]) || s[gruppe] == '*')))
					continue;
				p_text(&t, s, gruppe);
				p_text(&t, r, l + typ);
				p_text(&t, s + gruppe, i - gruppe);
				p_text(&t, r + l + typ, m - l - typ);
				p_text(&t, s + e, n - e);
				if (!t.fehler)
					einzeln(aus, t.d, t.n, tiefe + 1);
				free(t.d);
			}
			return;
		}
		k = i + 1 + (i + 1 < n && s[i + 1] == ':');
		if (gleich_wort(s + k, e - k, "any-link")) {
			ersetzt(aus, s, n, i, ":link", 5, e, tiefe);
			return;
		}
		if (platzhalter && k == i + 2 && (gleich_wort(s + k, e - k, "placeholder") || gleich_wort(s + k, e - k, "-webkit-input-placeholder"))) {
			ersetzt(aus, s, n, i, i > gruppe ? "" : "input", i > gruppe ? 0 : 5, e, tiefe);
			return;
		}
		if (!wort_in(PSEUDO, s + k, name_ende(s, n, k) - k) || (name_ende(s, n, k) < e && s[e - 1] != ')'))
			return;
		if (e - i > 5 && strncmp(s + i, ":not(", 5) == 0 && !nicht(aus, s, n, i, i + 5, e, tiefe))
			return;
	}
	if (aus->n > 0)
		p_zeichen(aus, ',');
	for (i = 0; i < n; i = e) {
		e = einfach_ende(s, n, i);
		/* [a="b" i] */
		k = e - 2;
		if (s[i] == '[' && e - i > 6 && strchr("iIsS", s[k]) != NULL && (isspace((unsigned char)s[k - 1]) || s[k - 1] == '"')) {
			p_text(aus, s + i, k - i);
			p_zeichen(aus, ']');
		} else {
			p_text(aus, s + i, e - i);
		}
	}
}

/* Selektorliste s[0..n) in einem Block mit der Liste eltern[0..en) */
static void selektoren(struct puffer *aus, const char *s, size_t n, const char *eltern, size_t en)
{
	size_t i, j, a, b;
	for (i = 0; i < n && aus->n < SEL_MAX && !aus->fehler; i = j + 1) {
		const char *r = s + i;
		size_t m;
		j = teil_ende(s, n, i);
		m = j - i;
		trimmen(&r, &m);
		if (en == 0) {
			einzeln(aus, r, m, 0);
			continue;
		}
		for (a = 0; a < en && aus->n < SEL_MAX && !aus->fehler; a = b + 1) {
			struct puffer t = { 0 };
			size_t k = 0, l;
			bool und = false;
			b = teil_ende(eltern, en, a);
			while (k < m) {
				if ((l = ueberspringen(r, m, k)) == k)
					l = k + 1;
				if (r[k] == '&' || (r[k] == ':' && m - k >= 6 && strncmp(r + k, ":scope", 6) == 0)) {
					l = k + (r[k] == '&' ? 1 : 6);
					/* „.x&“: Der Elementname müsste davor */
					if (k > 0 && !kombinator(r[k - 1]) && r[k - 1] != '(' && namenszeichen(eltern[a]))
						t.fehler = true;
					p_text(&t, eltern + a, b - a);
					und = true;
				} else {
					p_text(&t, r + k, l - k);
				}
				k = l;
			}
			if (!und && !t.fehler) {
				t.n = 0;
				p_text(&t, eltern + a, b - a);
				p_zeichen(&t, ' ');
				p_text(&t, r, m);
			}
			if (!t.fehler)
				einzeln(aus, t.d ? t.d : "", t.n, 0);
			else if (sel_rest < m + b - a)
				aus->fehler = true;
			else
				sel_rest -= m + b - a;
			free(t.d);
		}
	}
}

/* Medienabfrage s[0..n) als Bedingung in Klammern nach `aus` (leer: immer);
 * false: am Bildschirm nie */
static bool bedingung(struct puffer *aus, const char *s, size_t n)
{
	struct woerter w;
	size_t k = 0, i, tiefe = 0;
	bool umgekehrt = false, einfach = true;
	for (i = 0; i < n; i++) {
		if (strchr("\"'\\[]{}@;", s[i]) != NULL || (s[i] == '(' && ++tiefe > 32))
			return false;
		tiefe -= s[i] == ')' && tiefe > 0;
	}
	zerlegen(s, n, ' ', &w);
	if (w.n == 0)
		return false;
	if (gleich_wort(w.w[0], w.l[0], "only"))
		k++;
	else if (w.n > 1 && gleich_wort(w.w[0], w.l[0], "not") && w.w[1][0] != '(')
		umgekehrt = ++k;
	if (k < w.n && w.w[k][0] != '(' && !gleich_wort(w.w[k], w.l[k], "not")) {
		if (!gleich_wort(w.w[k], w.l[k], "screen") && !gleich_wort(w.w[k], w.l[k], "all"))
			return umgekehrt;
		k += k + 1 < w.n && gleich_wort(w.w[k + 1], w.l[k + 1], "and") ? 2 : 1;
	}
	if (k >= w.n)
		return !umgekehrt;
	for (i = k; i < w.n; i++)
		einfach &= w.w[i][0] == '(' || gleich_wort(w.w[i], w.l[i], "and");
	p_text(aus, umgekehrt ? "(not (" : einfach ? "" : "(", umgekehrt ? 6 : !einfach);
	p_text(aus, w.w[k], (size_t)(s + n - w.w[k]));
	p_text(aus, "))", umgekehrt ? 2 : !einfach);
	return true;
}

/* Länge s[0..n) in Pixeln */
static bool breite_px(const char *s, size_t n, double *px)
{
	char einheit[8];
	trimmen(&s, &n);
	if (n == 0 || !mass(s, n, px, einheit, sizeof einheit))
		return false;
	*px *= einheit[0] != '\0' ? je_einheit(einheit) : 0;
	return *px >= 0;
}

/* `a < b`, `a >= b` … mit dem Zeichen op[0..n): 1, −1, 0: unbekannt */
static int breite_vergleich(double a, const char *op, size_t n, double b)
{
	bool ja;
	if (n == 0 || n > 2 || (n == 2 && op[1] != '='))
		return 0;
	if (op[0] == '<')
		ja = n == 2 ? a <= b : a < b;
	else if (op[0] == '>')
		ja = n == 2 ? a >= b : a > b;
	else
		return 0;
	return ja ? 1 : -1;
}

/* Inhalt einer Klammer: `min-width: 50em`, `width >= 50em`,
 * `30em < width <= 50em`. 1: gilt, −1: gilt nicht, 0: fragt nach anderem */
static int breite_klammer(const char *s, size_t n)
{
	const double schirm = 640; /* wie je_einheit() */
	double v;
	size_t i, a, e;
	int links = 1, rechts = 1;
	trimmen(&s, &n);
	if (beginnt(s, 0, n, "min-width") || beginnt(s, 0, n, "max-width")) {
		for (i = 9; i < n && isspace((unsigned char)s[i]); i++)
			;
		if (i >= n || s[i] != ':' || !breite_px(s + i + 1, n - i - 1, &v))
			return 0;
		return ((s[1] | 32) == 'i' ? schirm >= v : schirm <= v) ? 1 : -1;
	}
	for (i = 0; i < n && !beginnt(s, i, n, "width"); i++)
		;
	e = i + 5;
	if (i >= n || (e < n && namenszeichen(s[e])))
		return 0;
	while (i > 0 && isspace((unsigned char)s[i - 1]))
		i--;
	while (e < n && isspace((unsigned char)s[e]))
		e++;
	if (i == 0 && e == n)
		return 0;
	if (i > 0) {
		for (a = i; a > 0 && strchr("<>=", s[a - 1]) != NULL; a--)
			;
		if (!breite_px(s, a, &v))
			return 0;
		links = breite_vergleich(v, s + a, i - a, schirm);
	}
	if (e < n) {
		for (a = e; a < n && strchr("<>=", s[a]) != NULL; a++)
			;
		if (!breite_px(s + a, n - a, &v))
			return 0;
		rechts = breite_vergleich(schirm, s + e, a - e, v);
	}
	return links == 0 || rechts == 0 ? 0 : links < 0 || rechts < 0 ? -1 : 1;
}

/* K269: Steht fest, ob „@media …“ s[0..n) auf diesem Gerät gilt (Bildschirm,
 * Breite)? 1: gilt immer, −1: nie, 0: Es fragt auch nach anderem.
 * Eigene Eigenschaften ersetzen wir, bevor libcss die Abfragen prüft:
 * `@media (width >= 50em) { :root { --rand: 18rem } }` schob sonst die Seite
 * um eine Spalte zur Seite, die es gar nicht gibt (esphome.io). */
static int breite_abfrage(const char *s, size_t n)
{
	bool offen = false;
	size_t i, j;
	trimmen(&s, &n);
	if (n <= 6)
		return 0;
	for (i = 6; i < n; i = j + 1) {
		struct puffer p = { 0 };
		struct woerter w = { 0 };
		int gilt = 1;
		j = teil_ende(s, n, i);
		if (!bedingung(&p, s + i, j - i))
			gilt = leer(s + i, j - i) ? 0 : -1;
		else if (p.n > 0)
			zerlegen(p.d, p.n, ' ', &w);
		for (size_t k = 0; k < w.n; k++) {
			const bool klammer_ = w.w[k][0] == '(' && w.l[k] > 2 && w.w[k][w.l[k] - 1] == ')';
			const int r = klammer_ ? breite_klammer(w.w[k] + 1, w.l[k] - 2) : 0;
			if (!klammer_ && !gleich_wort(w.w[k], w.l[k], "and")) {
				gilt = 0;
				break;
			}
			if (klammer_ && gilt >= 0)
				gilt = r < 0 ? -1 : r == 0 ? 0 : gilt;
		}
		if (p.fehler || w.n == WOERTER)
			gilt = 0;
		free(p.d);
		if (gilt > 0)
			return 1;
		offen |= gilt == 0;
	}
	return offen ? 0 : -1;
}

/* Gilt ein Stylesheet mit diesem media-Attribut für den Bildschirm? Breiten
 * misst je_einheit(); was wir nicht kennen, gilt. */
bool ns_medien_schirm(const char *m);
bool ns_medien_schirm(const char *m)
{
	const size_t n = strlen(m);
	const int d = design_abfrage(m, n);
	size_t i, j, k;
	if (d != 0 || leer(m, n))
		return d >= 0;
	for (i = 0; i < n; i = j + 1) {
		struct puffer p = { 0 };
		bool ja;
		j = teil_ende(m, n, i);
		ja = bedingung(&p, m + i, j - i);
		free(p.d);
		for (k = i; ja && k + 10 < j && !enthaelt(m + i, j - i, "not"); k++) {
			const bool kleinste = beginnt(m, k, j, "min-width"), groesste = beginnt(m, k, j, "max-width");
			const size_t a = k + 10 + strspn(m + k + 10, " "), e = a + strcspn(m + a, ") ");
			char einheit[8];
			double z;
			if ((kleinste || groesste) && e <= j && mass(m + a, e - a, &z, einheit, sizeof einheit) && (z *= je_einheit(einheit)) > 0)
				ja = kleinste ? z <= 640 : z >= 640;
		}
		if (ja)
			return true;
	}
	return false;
}

/* `@media` und `@container` (dessen Breite gilt als die des Fensters) im
 * Block mit der Abfrage um[0..un) nach `aus`. false: Es gilt nie. */
static bool abfrage(struct puffer *aus, const char *s, size_t n, const char *um, size_t un, bool behaelter)
{
	struct puffer t = { 0 };
	size_t i, j, a, b;
	bool gut = false;
	trimmen(&s, &n);
	if (behaelter) {
		/* „name (inline-size > 30em)“ */
		for (i = 0; i < n && s[i] != '('; i++)
			;
		if (i >= n || (i > 0 && namenszeichen(s[i - 1])))
			return false;
		while (i < n) {
			bool in = beginnt(s, i, n, "inline-size"), bl = beginnt(s, i, n, "block-size");
			p_text(&t, in ? "width" : bl ? "height" : s + i, in ? 5 : bl ? 6 : 1);
			i += in ? 11 : bl ? 10 : 1;
		}
		if (t.fehler)
			return false;
		s = t.d;
		n = t.n;
	}
	if (un == 0) {
		um = "all";
		un = 3;
	}
	for (a = 0; a < un && aus->n < 2000; a = b + 1) {
		b = teil_ende(um, un, a);
		for (i = 0; i < n && aus->n < 2000; i = j + 1) {
			const size_t vor = aus->n;
			struct puffer c = { 0 }, d = { 0 };
			j = teil_ende(s, n, i);
			if (bedingung(&c, um + a, b - a) && bedingung(&d, s + i, j - i)) {
				if (vor > 0)
					p_zeichen(aus, ',');
				p_text(aus, c.d ? c.d : "", c.n);
				p_text(aus, " and ", c.n > 0 && d.n > 0 ? 5 : 0);
				p_text(aus, d.d ? d.d : "", d.n);
				p_text(aus, "all", c.n + d.n == 0 ? 3 : 0);
				gut = true;
			}
			free(c.d);
			free(d.d);
		}
	}
	free(t.d);
	return gut;
}

/* Können wir, wonach `@supports` s[0..n) fragt? */
static bool kann(const char *s, size_t n, int tiefe)
{
	static const char NAMEN[] = "display gap grid-gap row-gap column-gap grid-template-columns flex flex-wrap flex-direction color background "
				    "background-color background-size width height margin padding position float opacity border-radius box-shadow aspect-ratio";
	static const char *const FEHLT[] = { "sticky", "lab", "lch", "color-mix", "color(", "subgrid", "masonry" };
	struct woerter w;
	size_t k, j;
	bool ja = false, umgekehrt = false, und = false, erste = true;
	zerlegen(s, n, ' ', &w);
	for (k = 0; k < w.n; k++) {
		const char *t = w.w[k];
		size_t m = w.l[k], e;
		bool x = false;
		if (gleich_wort(t, m, "not")) {
			umgekehrt = !umgekehrt;
			continue;
		}
		if (gleich_wort(t, m, "and") || gleich_wort(t, m, "or")) {
			und = m == 3;
			continue;
		}
		if (t[0] == '(' && m > 2 && tiefe < 8) {
			t++;
			m -= 2;
			trimmen(&t, &m);
			e = name_ende(t, m, 0);
			if (e == 0 || memchr(t + e, ':', m - e) == NULL || t[e] == '(' || gleich_wort(t, e, "not")) {
				x = kann(t, m, tiefe + 1);
			} else {
				x = (m > 2 && t[0] == '-' && t[1] == '-') || wort_in(NAMEN, t, e);
				for (j = 0; j < sizeof FEHLT / sizeof FEHLT[0]; j++)
					x &= !enthaelt(t + e, m - e, FEHLT[j]);
			}
		}
		x ^= umgekehrt;
		ja = erste ? x : und ? ja && x : ja || x;
		umgekehrt = erste = false;
	}
	return ja;
}

/* Ende der Adresse am Anfang von s[0..n): url(…) oder Zeichenkette; 0: keine */
static size_t adresse_ende(const char *s, size_t n)
{
	const bool url = beginnt(s, 0, n, "url(");
	size_t i = url ? 4 : 0, j;
	while (i < n && isspace((unsigned char)s[i]))
		i++;
	if (i < n && (s[i] == '"' || s[i] == '\'')) {
		j = ueberspringen(s, n, i);
		if (j < i + 2 || s[j - 1] != s[i])
			return 0;
	} else {
		for (j = i; j < n && strchr("()\"'", s[j]) == NULL; j++)
			j += s[j] == '\\';
	}
	while (url && j < n && isspace((unsigned char)s[j]))
		j++;
	if (url)
		return j < n && s[j] == ')' ? j + 1 : 0;
	return s[0] == '"' || s[0] == '\'' ? j : 0;
}

/* `@import` mit s[0..n) dahinter: Adresse, `layer(…)`, `supports(…)`,
 * Medienliste. Ausgegeben wird es nur, wenn es am Bildschirm gelten kann. */
static void einbinden(struct puffer *aus, const char *s, size_t n)
{
	struct puffer t = { 0 };
	size_t a, i, k;
	trimmen(&s, &n);
	a = n > 0 ? adresse_ende(s, n) : 0;
	if (a == 0)
		return;
	for (i = a;; i = k) {
		while (i < n && isspace((unsigned char)s[i]))
			i++;
		if (beginnt(s, i, n, "supports(")) {
			k = klammer_ende(s, n, i + 9) + 1;
			if (k > n || !kann(s + i + 8, k - i - 8, 0))
				return;
		} else if (beginnt(s, i, n, "layer") && name_ende(s, n, i) == i + 5) {
			k = i + 5;
			if (k < n && s[k] == '(')
				k = klammer_ende(s, n, k + 1) + 1;
			if (k > n)
				return;
		} else {
			break;
		}
	}
	if (i >= n || abfrage(&t, s + i, n - i, NULL, 0, false)) {
		p_zeichen(aus, UNSER);
		p_text(aus, "import ", 7);
		p_text(aus, s, a);
		p_text(aus, " ", t.n > 0);
		p_text(aus, t.d ? t.d : "", t.n);
		p_zeichen(aus, ';');
	}
	free(t.d);
}

/* Schichten der Seite in der Reihenfolge, in der sie auftauchen */
static struct puffer schichten;

/* Rang der Schicht s[0..n): spätere gehen vor, ohne Schicht am meisten
 * (css_language.c). Innere (`a.b`) zählen wie ihre äussere. */
static uint8_t schicht(const char *s, size_t n)
{
	size_t i = 0, j;
	uint8_t r = 1;
	trimmen(&s, &n);
	n = name_ende(s, n, 0);
	for (; i < schichten.n; i = j + 1, r += r < 30) {
		for (j = i; schichten.d[j] != ' '; j++)
			;
		if (n > 0 && j - i == n && memcmp(schichten.d + i, s, n) == 0)
			return r;
	}
	if (schichten.n < 2000) {
		p_text(&schichten, s, n);
		p_zeichen(&schichten, ' ');
	}
	return r;
}

/* Ausgabe: offene Regel (und Abfrage) schliessen */
static void zu(struct ebenen *k, struct puffer *aus, bool medium)
{
	if (k->regel)
		p_zeichen(aus, '}');
	k->regel = false;
	if (medium && k->medium) {
		p_zeichen(aus, '}');
		k->medium = false;
	}
}

static void rang_setzen(struct ebenen *k, struct puffer *aus, uint8_t rang)
{
	char t[20];
	if (k->rang == rang)
		return;
	k->rang = rang;
	p_text(aus, t, (size_t)snprintf(t, sizeof t, "%cns-rang %u;", UNSER, rang));
}

/* Block mit dem Vorspann s[0..n) */
static void hinab(struct ebenen *k, struct puffer *aus, const char *s, size_t n)
{
	const struct ebene o = k->n > 0 ? k->e[k->n - 1] : (struct ebene){ 0 };
	struct ebene e = o;
	struct puffer t = { 0 };
	const char *p = k->p.d;
	if (k->tiefer > 0 || k->n >= EBENEN || o.weg) {
		k->tiefer++;
		return;
	}
	trimmen(&s, &n);
	e.ab = (uint32_t)k->p.n;
	if (n == 0 || (s[0] == '-' && n > 1 && s[1] == '-')) {
		e.weg = true;
	} else if (s[0] != '@' || beginnt(s, 0, n, "@scope")) {
		if (s[0] == '@') {
			size_t a = 6, z;
			while (a < n && s[a] != '(')
				a++;
			z = a < n ? klammer_ende(s, n, a + 1) : n;
			s += a < n ? a + 1 : n;
			n = z < n ? z - a - 1 : 0;
		}
		platzhalter = e.platz = nur_platzhalter(s, n);
		selektoren(&t, s, n, p + o.sel, o.sel_n);
		platzhalter = false;
		e.sel = e.ab;
		e.sel_n = (uint32_t)t.n;
		e.weg = t.n == 0 || o.platz; /* in `::placeholder` trifft `&` nichts */
	} else if (beginnt(s, 0, n, "@media") || beginnt(s, 0, n, "@container")) {
		const size_t a = s[1] == 'm' || s[1] == 'M' ? 6 : 10;
		e.weg = !abfrage(&t, s + a, n - a, p + o.med, o.med_n, a == 10);
		e.med = e.ab;
		e.med_n = (uint32_t)t.n;
	} else if (beginnt(s, 0, n, "@layer")) {
		if (o.rang == 0)
			e.rang = schicht(s + 6, n - 6);
	} else {
		e.weg = !beginnt(s, 0, n, "@supports") || !kann(s + 9, n - 9, 0);
	}
	if (t.fehler)
		k->p.fehler = true;
	p_text(&k->p, t.d ? t.d : "", t.n);
	free(t.d);
	zu(k, aus, e.med != o.med || e.med_n != o.med_n || e.rang != o.rang);
	k->e[k->n++] = e;
}

static void ebnen(struct ebenen *k, struct puffer *aus, const char *s, size_t n)
{
	size_t i = 0, a, j;
	while (i < n && !aus->fehler && !k->p.fehler) {
		luft();
		const struct ebene *e = k->n > 0 ? &k->e[k->n - 1] : NULL;
		size_t tiefe = 0;
		if (isspace((unsigned char)s[i]) || s[i] == ';') {
			i++;
			continue;
		}
		if (strncmp(s + i, "<!--", 4) == 0 || strncmp(s + i, "-->", 3) == 0) {
			i += s[i] == '<' ? 4 : 3;
			continue;
		}
		if (s[i] == '}') {
			i++;
			if (k->tiefer > 0) {
				k->tiefer--;
			} else if (e != NULL) {
				const struct ebene o = k->n > 1 ? e[-1] : (struct ebene){ 0 };
				zu(k, aus, e->med != o.med || e->med_n != o.med_n || e->rang != o.rang);
				k->p.n = e->ab;
				k->n--;
			}
			continue;
		}
		for (a = i; i < n; i++) {
			if ((j = ueberspringen(s, n, i)) != i) {
				i = j - 1;
				continue;
			}
			if (s[i] == '(' || s[i] == '[')
				tiefe++;
			else if ((s[i] == ')' || s[i] == ']') && tiefe > 0)
				tiefe--;
			else if (tiefe == 0 && (s[i] == ';' || s[i] == '{' || s[i] == '}'))
				break;
		}
		if (i < n && s[i] == '{') {
			hinab(k, aus, s + a, i - a);
			i++;
			continue;
		}
		if (k->tiefer > 0 || (e != NULL && e->weg))
			continue;
		if (s[a] == '@') {
			if (beginnt(s, a, i, "@layer")) {
				for (a += 6; a < i; a = j + 1)
					schicht(s + a, (j = teil_ende(s, i, a)) - a);
			} else if (e == NULL && beginnt(s, a, i, "@import")) {
				einbinden(aus, s + a + 7, i - a - 7);
			} else if (e == NULL && beginnt(s, a, i, "@charset")) {
				p_zeichen(aus, UNSER);
				p_text(aus, s + a + 1, i - a - 1);
				p_zeichen(aus, ';');
			} else if (e == NULL && beginnt(s, a, i, "@namespace")) {
				/* Vorsilbe oder keine, dann eine Adresse mit „:“ */
				size_t m;
				for (a += 10; a < i && isspace((unsigned char)s[a]); a++)
					;
				j = name_ende(s, i, a);
				for (j = j < i && s[j] == '(' ? a : j; j < i && isspace((unsigned char)s[j]); j++)
					;
				m = j < i ? adresse_ende(s + j, i - j) : 0;
				if (m > 0 && memchr(s + j, ':', m) != NULL) {
					p_zeichen(aus, UNSER);
					p_text(aus, "namespace ", 10);
					p_text(aus, s + a, j + m - a);
					p_zeichen(aus, ';');
				}
			}
			continue;
		}
		if (e == NULL || e->sel_n == 0)
			continue;
		if (!k->regel) {
			if (!k->medium) {
				rang_setzen(k, aus, e->rang);
				if (e->med_n > 0) {
					p_zeichen(aus, UNSER);
					p_text(aus, "media ", 6);
					p_text(aus, k->p.d + e->med, e->med_n);
					p_zeichen(aus, '{');
					k->medium = true;
				}
			}
			p_text(aus, k->p.d + e->sel, e->sel_n);
			p_zeichen(aus, '{');
			k->regel = true;
		}
		p_text(aus, "ns-", e->platz ? 3 : 0);
		p_text(aus, s + a, i - a);
		p_zeichen(aus, ';');
	}
	/* Zwischen zwei Stücken kommen Stücke anderer Stylesheets */
	if (k->n == 0)
		rang_setzen(k, aus, 0);
	if (k->p.fehler)
		aus->fehler = true;
}

/* ----------------------------------- eigene Eigenschaften je Regel
 *
 * `.knopf { --grund: grau; background: var(--grund) }` und `.knopf--rot {
 * --grund: rot }`: Was ein Element mit beiden Klassen bekommt, steht in
 * keiner Regel. Darum merkt sich die Seite Regeln mit var(), und eine Regel,
 * die Eigenschaften setzt, schreibt die ihres Stamms (gleicher Anfang der
 * Klasse) neu dazu: `.knopf.knopf--rot { background: rot }`. */

#define EIGEN_MAX 8192	      /* Angaben, in denen gesucht wird */
#define STAMM_MAX (128u << 10) /* je Seite gemerkt */

struct stamm {
	struct stamm *naechster;
	uint32_t hash; /* der Klasse */
	const char *text; /* Angaben mit var() */
	uint32_t text_n, sel_n, ab, bis; /* in sel: die Klasse */
	char sel[];
};

static struct stamm *staemme[64], **stamm_ende[64];
/* die Angaben, verkettet zum Freigeben */
static struct angaben {
	struct angaben *vor;
	char d[];
} *angaben;
static size_t stamm_bytes, abwandeln_rest;

/* In „CSS Modules“ heissen Stamm und Abwandlung `.Knopf_stamm__x1Y2z` und
 * `.Knopf_rot__x1Y2z` (oder `.knopf-module__x1Y2z__rot`): Gemeinsam ist nur
 * das Bauteil, `.Knopf`. Seine Länge; andere Klassen: die ganze */
static size_t bauteil(const char *s, size_t n)
{
	size_t i = 1, j;
	while (i < n && s[i] != '_')
		i++;
	for (j = i + 2; j + 1 < n; j++)
		if (s[j] == '_' && s[j + 1] == '_')
			return i;
	return n;
}

/* Angaben s[0..n) ohne eigene Eigenschaften ersetzt nach `aus`; `nur`: nur
 * die, in denen eine aus ort.text vorkommt */
/* Farbe s[0..n) als 0xAARRGGBB: `#…`, rgb(), rgba(), weiss, schwarz, durchsichtig */
static bool farbe_lesen(const char *s, size_t n, uint32_t *f)
{
	size_t i, k;
	while (n > 0 && isspace((unsigned char)*s)) {
		s++;
		n--;
	}
	while (n > 0 && isspace((unsigned char)s[n - 1]))
		n--;
	if (n > 3 && n <= 9 && s[0] == '#') {
		uint32_t w = 0;
		for (i = 1; i < n; i++) {
			const char c = s[i] | 32;
			if (!isxdigit((unsigned char)c))
				return false;
			w = w << 4 | (uint32_t)(c <= '9' ? c - '0' : c - 'a' + 10);
			if (n <= 5)
				w = w << 4 | (w & 15);
		}
		if (n == 6 || n == 8)
			return false;
		*f = n == 4 || n == 7 ? 0xFF000000u | w : w >> 8 | w << 24;
		return true;
	}
	if (n >= 10 && n < 60 && strncasecmp(s, "rgb", 3) == 0 && s[n - 1] == ')') {
		char t[60], *p = t, *e;
		double z[4] = { 0, 0, 0, 1 };
		memcpy(t, s, n - 1);
		t[n - 1] = 0;
		p += s[3] == '(' ? 4 : 5;
		for (k = 0; k < 4; k++) {
			while (isspace((unsigned char)*p) || *p == ',' || *p == '/')
				p++;
			const double w = strtod(p, &e);
			if (e == p)
				break;
			z[k] = w;
			p = e;
			if (*p == '%') {
				z[k] *= k == 3 ? .01 : 2.55;
				p++;
			}
		}
		if (k < 3 || *p != 0)
			return false;
		for (*f = 0, i = 0; i < 4; i++) {
			const double w = i == 0 ? z[3] * 255 : z[i - 1];
			*f = *f << 8 | (uint32_t)(w < 0 ? 0 : w > 255 ? 255 : w + .5);
		}
		return true;
	}
	*f = gleich_wort(s, n, "white") ? 0xFFFFFFFFu : gleich_wort(s, n, "black") ? 0xFF000000u : 0;
	return *f != 0 || gleich_wort(s, n, "transparent");
}

/* `color: var(--x)` und ihre Geschwister s[0..n) mit Merker nach `aus` */
static bool farbe_merken(struct puffer *aus, const char *s, size_t n)
{
	static const char *const NAMEN[] = { "color", "background-color", "background", "border-color", "border-top-color", "border-bottom-color" };
	struct puffer p = { 0 };
	size_t d = 0, a, b, k, i;
	uint32_t f, h;
	char t[32];
	bool gut, schrift, rgb;
	size_t v, e, na, ne, wn;
	const char *w;
	while (n > 0 && isspace((unsigned char)*s)) {
		s++;
		n--;
	}
	while (d < n && s[d] != ':')
		d++;
	for (k = d; k > 0 && isspace((unsigned char)s[k - 1]); k--)
		;
	for (i = 0; i < sizeof NAMEN / sizeof NAMEN[0] && !gleich_wort(s, k, NAMEN[i]); i++)
		;
	if (i == sizeof NAMEN / sizeof NAMEN[0])
		return false;
	schrift = i == 0;
	for (a = d + 1; a < n && isspace((unsigned char)s[a]); a++)
		;
	/* auch `rgb(var(--x))` und `rgba(var(--x), .75)` */
	rgb = beginnt(s, a, n, "rgb(") || beginnt(s, a, n, "rgba(");
	for (v = rgb ? a + (s[a + 3] == '(' ? 4 : 5) : a; v < n && isspace((unsigned char)s[v]); v++)
		;
	if (!beginnt(s, v, n, "var(") || (e = klammer_ende(s, n, v + 4)) >= n)
		return false;
	b = rgb ? klammer_ende(s, n, e + 1) : e;
	if (b >= n)
		return false;
	b++;
	for (na = v + 4; isspace((unsigned char)s[na]); na++)
		;
	for (ne = na; namenszeichen(s[ne]); ne++)
		;
	for (i = b; i < n && isspace((unsigned char)s[i]); i++)
		;
	if (i < n && s[i] != '!')
		return false;
	var_ersetzen(&p, s + a, b - a, 0);
	/* (`color: transparent` lässt y3_deklaration weg: Schrift aus einem Verlauf) */
	/* (`--alpha` in derselben Regel hindert `rgba(var(--x), var(--alpha))` nicht) */
	gut = !p.fehler && (rgb ? !eigen_suchen(s + na, ne - na, &w, &wn) : !ort.treffer) && p.d != NULL && farbe_lesen(p.d, p.n, &f) && !(schrift && f >> 24 == 0);
	free(p.d);
	if (!gut)
		return false;
	h = (hash(s + na, ne - na) & ~1u) | rgb;
	for (d = ort_farben_n; d > 0 && (ort_farben[d - 1].name != h || ort_farben[d - 1].farbe != f); d--)
		;
	if (d-- == 0) {
		d = ort_farben_n;
		if (d == ORT_FARBEN)
			return false;
		if (d % 256 == 0) {
			void *neu = realloc(ort_farben, (d + 256) * sizeof *ort_farben);
			if (neu == NULL)
				return false;
			ort_farben = neu;
		}
		ort_farben[d].name = h;
		ort_farben[d].farbe = f;
		ort_farben_n++;
	}
	p_text(aus, s, k);
	snprintf(t, sizeof t, ":rgba(90,%u,%u,0)", (unsigned)(d >> 8), (unsigned)(d & 255));
	p_text(aus, t, strlen(t));
	p_text(aus, s + i, n - i);
	return true;
}

/* select.c-Kopie: Farbe eines fertig gewählten Stils */
void ns_farbe_am_ort(uint32_t *farbe, void *knoten, css_select_handler *h, void *pw);
void ns_farbe_am_ort(uint32_t *farbe, void *knoten, css_select_handler *h, void *pw)
{
	const size_t nr = *farbe & 0xFFFF;
	uint16_t passt[32];
	uint32_t name;
	size_t k, n, tief;
	bool rgb;
	int sprung = 0;
	if ((*farbe & 0xFFFF0000u) != ORT_MERKER || nr >= ort_farben_n)
		return;
	*farbe = ort_farben[nr].farbe;
	name = ort_farben[nr].name & ~1u;
	rgb = ort_farben[nr].name & 1;
suchen:
	for (n = 0, k = ort_setzer_n; k-- > 0 && n < sizeof passt / sizeof passt[0]; )
		if (ort_setzer[k].name == name)
			passt[n++] = (uint16_t)k;
	for (tief = 0; n > 0 && knoten != NULL && tief < 100; tief++) {
		for (k = 0; k < n; k++) {
			struct ort_setzer *z = &ort_setzer[passt[k]];
			bool ja = false;
			if (h->node_has_class(pw, knoten, z->klasse, &ja) != CSS_OK || !ja)
				continue;
			if (!z->gelesen) {
				struct puffer p = { 0 };
				const size_t wl = strlen(z->wert);
				/* `--knopf: var(--schrift)`: Was --schrift ist, sagt wieder der Ort */
				if (beginnt(z->wert, 0, wl, "var(") && klammer_ende(z->wert, wl, 4) == wl - 1) {
					size_t i = 4, e;
					while (isspace((unsigned char)z->wert[i]))
						i++;
					for (e = i; namenszeichen(z->wert[e]); e++)
						;
					z->weiter = hash(z->wert + i, e - i) & ~1u;
				}
				ort.sel_n = ort.text_n = 0;
				var_rest = 1u << 14;
				var_ersetzen(&p, z->wert, strlen(z->wert), 0);
				z->gueltig = !p.fehler && p.d != NULL && ((z->tripel = tripel_lesen(p.d, p.n, &z->farbe)) || farbe_lesen(p.d, p.n, &z->farbe));
				z->gelesen = true;
				free(p.d);
				free(z->wert);
				z->wert = NULL;
			}
			if (z->gueltig && z->tripel == rgb)
				*farbe = rgb ? (*farbe & 0xFF000000u) | (z->farbe & 0xFFFFFFu) : z->farbe;
			if (z->weiter != 0 && sprung++ < 4) {
				name = z->weiter; /* am selben Element beginnend */
				goto suchen;
			}
			return;
		}
		if (h->parent_node(pw, knoten, &knoten) != CSS_OK)
			return;
	}
}

static void angaben_ersetzen(struct puffer *aus, const char *s, size_t n, bool nur)
{
	size_t i, e, vor;
	const char *w;
	const bool klein = eigen_suchen("--tw-scale-x", 12, &w, &vor); /* `scale-0` */
	for (i = 0; i < n && !aus->fehler; i = e + 1) {
		e = wert_ende(s, n, i);
		vor = aus->n;
		if (e - i > sizeof TW + 1 && memcmp(s + i, TW, sizeof TW - 1) == 0 && (s[i + sizeof TW - 1] | 1) == 'y' && s[i + sizeof TW] == ':' && !nur) {
			p_text(aus, "-w-", 3);
			var_ersetzen(aus, s + i + sizeof TW - 1, e - i - sizeof TW + 1, 0);
			p_zeichen(aus, ';');
			continue;
		}
		if (e == i || (s[i] == '-' && s[i + 1] == '-') || (!klein && enthaelt(s + i, e - i, "var(--tw-translate-")))
			continue;
		ort.treffer = false;
		if (nur || !ns_css_ort || !farbe_merken(aus, s + i, e - i)) {
			ort.treffer = false;
			var_ersetzen(aus, s + i, e - i, 0);
		}
		p_zeichen(aus, ';');
		if (nur && !ort.treffer && !aus->fehler)
			aus->d[aus->n = vor] = 0;
	}
}

static void merken(const char *sel, size_t sn, const char *t, size_t tn)
{
	struct angaben *g = NULL;
	size_t a, e, i, k, gn = 0;
	if (nochmal != NULL || stamm_bytes + sn + tn > STAMM_MAX || (g = malloc(sizeof *g + tn + 1)) == NULL)
		return;
	for (i = 0; i < tn; i = e + 1) {
		e = wert_ende(t, tn, i);
		for (k = i; k < e && !beginnt(t, k, e, "var("); k++)
			;
		if (k < e && !(t[i] == '-' && t[i + 1] == '-')) {
			memcpy(g->d + gn, t + i, e - i);
			gn += e - i;
			g->d[gn++] = ';';
		}
	}
	g->vor = angaben;
	angaben = g;
	stamm_bytes += gn;
	for (a = 0; a < sn; a = e + 1) {
		const char *s = sel + a;
		size_t n = (e = teil_ende(sel, sn, a)) - a;
		trimmen(&s, &n);
		for (i = 0; i < n; i = k) {
			struct stamm *x;
			k = kombinator(s[i]) ? i + 1 : einfach_ende(s, n, i);
			if (s[i] != '.' || stamm_bytes > STAMM_MAX || (x = malloc(sizeof *x + n)) == NULL)
				continue;
			stamm_bytes += sizeof *x + n;
			*x = (struct stamm){ NULL, hash(s + i, bauteil(s + i, k - i)), g->d, (uint32_t)gn, (uint32_t)n, (uint32_t)i, (uint32_t)k };
			memcpy(x->sel, s, n);
			i = x->hash % 64;
			*(staemme[i] != NULL ? stamm_ende[i] : &staemme[i]) = x;
			stamm_ende[i] = &x->naechster;
		}
	}
}

/* Klassen des Elements, dessen `style` gerade gelesen wird (box_construct.c) */
static const char *el_klassen;
static size_t el_klassen_n;

void ns_css_element(const char *k, size_t n)
{
	el_klassen = k;
	el_klassen_n = n;
}

/* `style="--x: 126px"` und `.a { margin-top: var(--x) }`: Die Angaben der
 * Klassen, in denen eine Eigenschaft aus ort.text vorkommt */
static void klassen_angaben(struct puffer *a)
{
	size_t i, e;
	char w[128];
	for (i = 0; i < el_klassen_n; i = e) {
		const struct stamm *x;
		size_t l;
		while (i < el_klassen_n && isspace((unsigned char)el_klassen[i]))
			i++;
		for (e = i; e < el_klassen_n && !isspace((unsigned char)el_klassen[e]); e++)
			;
		l = e - i + 1;
		if (l < 2 || l > sizeof w)
			continue;
		w[0] = '.';
		memcpy(w + 1, el_klassen + i, l - 1);
		for (x = staemme[hash(w, bauteil(w, l)) % 64]; x != NULL; x = x->naechster)
			if (x->ab == 0 && x->bis == l && x->sel_n == l && memcmp(x->sel, w, l) == 0)
				angaben_ersetzen(a, x->text, x->text_n, true);
	}
}

/* Die Regel `sel` mit den Angaben in ort.text wandelt gemerkte ab */
static void abwandeln(struct puffer *aus, const char *sel, size_t sn)
{
	size_t a, e, i;
	for (a = 0; a < sn; a = e + 1) {
		const char *s = sel + a;
		size_t n = (e = teil_ende(sel, sn, a)) - a, k, teil;
		trimmen(&s, &n);
		if (n < 3 || s[0] != '.' || letzte_gruppe(s, n) != 0)
			continue;
		k = einfach_ende(s, n, 0);
		teil = bauteil(s, k);
		for (i = 2; i < k; i++) {
			const uint32_t h = hash(s, i);
			const struct stamm *x = (s[i] == '-' || s[i] == '_') && s[i - 1] != s[i] ? staemme[h % 64] : NULL;
			for (; x != NULL; x = x->naechster) {
				struct puffer neu = { 0 };
				size_t vor = aus->n, kopf;
				const size_t xn = x->bis - x->ab, xt = bauteil(x->sel + x->ab, xn);
				if (x->hash != h || xt != i || memcmp(x->sel + x->ab, s, i) != 0 ||
				    (xt < xn && (teil != i || (xn == k && memcmp(x->sel + x->ab, s, k) == 0))))
					continue;
				if (abwandeln_rest < x->text_n + x->sel_n + n)
					return;
				abwandeln_rest -= x->text_n + x->sel_n + n;
				p_text(&neu, x->sel, x->bis);
				p_text(&neu, s, n);
				p_text(&neu, x->sel + x->bis, x->sel_n - x->bis);
				ort.sel = neu.d;
				ort.sel_n = neu.n;
				p_text(aus, neu.d ? neu.d : "", neu.n);
				p_zeichen(aus, '{');
				kopf = aus->n;
				angaben_ersetzen(aus, x->text, x->text_n, true);
				if (neu.fehler)
					aus->fehler = true;
				if (!aus->fehler && aus->n == kopf)
					aus->d[aus->n = vor] = 0;
				else
					p_zeichen(aus, '}');
				free(neu.d);
			}
		}
	}
}

/* Eingeebneter Text: var() je Regel ersetzen. `medium`: beginnt in @media */
SCHNELL static void regeln(struct puffer *aus, const char *s, size_t n, bool medium)
{
	size_t i = 0, j, a;
	while (i < n && !aus->fehler) {
		luft();
		const char *t;
		size_t tn, k;
		bool eigen = false, nutzt = false, andere = false;
		for (a = i; i < n && s[i] != '{' && s[i] != '}' && s[i] != ';'; i = (j = ueberspringen(s, n, i)) != i ? j : i + 1)
			;
		if (i >= n || s[i] != '{' || s[a] == UNSER) {
			medium = i < n && s[i] != '}' && (medium || s[i] == '{');
			i += i < n;
			p_text(aus, s + a, i - a);
			continue;
		}
		t = s + i + 1;
		for (tn = 0; tn < n - i - 1 && t[tn] != '}'; tn += tn < n - i - 1 && t[tn] != '}') {
			const size_t b = tn;
			tn = wert_ende(t, n - i - 1, b);
			if (t[b] == '-' && t[b + 1] == '-') {
				eigen = true;
				andere |= tn - b > sizeof TW && memcmp(t + b, TW, sizeof TW - 1) == 0;
				continue;
			}
			andere = true;
			for (k = b; k < tn && !nutzt; k++)
				nutzt = beginnt(t, k, tn, "var(");
		}
		ort.sel = s + a;
		ort.sel_n = i - a;
		ort.text = t;
		ort.text_n = eigen && tn <= EIGEN_MAX ? tn : 0;
		if (andere) {
			p_text(aus, s + a, i + 1 - a);
			angaben_ersetzen(aus, t, tn, false);
			p_zeichen(aus, '}');
		}
		if (ort.text_n > 0)
			abwandeln(aus, s + a, i - a);
		if (nutzt && !medium && tn <= EIGEN_MAX)
			merken(s + a, i - a, t, tn);
		i += tn + 2;
	}
	memset(&ort, 0, sizeof ort);
}

/* Zweiter Durchgang: calc(), rgb()/hsl(), logische Eigenschaften, Y3 */
SCHNELL static void umschreiben(struct puffer *aus, const char *s, size_t n)
{
	size_t i = 0;
	bool name_erwartet = true; /* nach '{' oder ';' */
	/* Vor diesen Stellen ist nichts mehr zu finden: In einem Wert beginnt
	 * keine Angabe, in einem calc() ohne Ergebnis kein brauchbares. Sonst
	 * ginge jede offene Klammer erneut bis ans Ende. */
	size_t wert_ab = 0, calc_ab = 0, farbe_ab = 0;
	svg_regel = NULL;
	while (i < n) {
		luft();
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			p_text(aus, s + i, j - i);
			i = j;
			continue;
		}
		if (name_erwartet && i >= wert_ab && (isalpha((unsigned char)s[i]) || (s[i] == '-' && i + 1 < n && s[i + 1] == 'w'))) {
			size_t a = i, k, d;
			while (i < n && namenszeichen(s[i]))
				i++;
			/* Y3: border-radius, box-shadow, Grid, Hilfseigenschaften */
			for (d = i; d < n && isspace((unsigned char)s[d]); d++)
				;
			if (d < n && s[d] == ':') {
				size_t v1 = wert_ende(s, n, d + 1);
				if ((v1 >= n || s[v1] != '{') && y3_deklaration(aus, s + a, i - a, s + d + 1, v1 - d - 1, s, n)) {
					i = v1;
					name_erwartet = false;
					continue;
				}
				wert_ab = v1;
				genau = rechnet_genau(s + a, i - a);
			}
			for (k = 0; k < sizeof LOGISCH / sizeof LOGISCH[0]; k++) {
				size_t m = strlen(LOGISCH[k][0]);
				if (i - a == m && strncasecmp(s + a, LOGISCH[k][0], m) == 0) {
					size_t b = i;
					while (b < n && isspace((unsigned char)s[b]))
						b++;
					if (b < n && s[b] == ':') {
						p_text(aus, LOGISCH[k][1], strlen(LOGISCH[k][1]));
						logisch_umbenannt++;
						break;
					}
				}
			}
			if (k == sizeof LOGISCH / sizeof LOGISCH[0])
				p_text(aus, s + a, i - a);
			name_erwartet = false;
			continue;
		}
		if (s[i] == '{' || s[i] == ';')
			name_erwartet = true, genau = false;
		else if (!isspace((unsigned char)s[i]))
			name_erwartet = false;
		if (i >= calc_ab && rechnung(s, i, n) > 0 && (i == 0 || !namenszeichen(s[i - 1]))) {
			size_t e = klammer_ende(s, n, i + rechnung(s, i, n));
			calc_ab = e;
			if (e < n && calc_rechnen(s + i, e - i + 1, aus)) {
				calc_gerechnet++;
				i = e + 1;
				continue;
			}
		}
		if (i >= farbe_ab && (beginnt(s, i, n, "rgb(") || beginnt(s, i, n, "rgba(") || beginnt(s, i, n, "hsl(") || beginnt(s, i, n, "hsla("))) {
			size_t nn = s[i + 3] == '(' ? 3 : 4;
			if (i + nn < n && s[i + nn] == '(') {
				size_t e = klammer_ende(s, n, i + nn + 1);
				farbe_ab = e;
				if (e < n && farbe_umschreiben(s + i, nn, s + i + nn + 1, e - i - nn - 1, aus)) {
					farben_umgeschrieben++;
					i = e + 1;
					continue;
				}
			}
		}
		/* Adressen bleiben, wie sie sind (`url(/m/3e5fa1.png)`) */
		if (i < wert_ab && beginnt(s, i, n, "url(")) {
			const size_t e = klammer_ende(s, n, i + 4);
			p_text(aus, s + i, e - i);
			i = e;
			continue;
		}
		/* K263: `-1e4px`, so kürzen Werkzeuge -10000px */
		if (i < wert_ab && isdigit((unsigned char)s[i]) && i + 2 < n && (s[i + 1] | 32) == 'e' && s[i + 2] > '0' && s[i + 2] < '7' &&
		    (i + 3 >= n || !isdigit((unsigned char)s[i + 3])) && i > 0 && (s[i - 1] == '-' ? i < 2 || !namenszeichen(s[i - 2]) : !namenszeichen(s[i - 1])) && s[i - 1] != '#' && s[i - 1] != '.') {
			p_zeichen(aus, s[i]);
			p_text(aus, "000000", (size_t)(s[i + 2] - '0'));
			i += 3;
			continue;
		}
		p_zeichen(aus, s[i]);
		if (s[i] == '-' && i + 1 < n && isdigit((unsigned char)s[i + 1])) {
			i++;
			continue;
		}
		/* mitten in einem Wort beginnt nichts davon: am Stück */
		if (namenszeichen(s[i++])) {
			size_t a = i;
			while (i < n && namenszeichen(s[i]))
				i++;
			p_text(aus, s + a, i - a);
		}
	}
}

static void ebenen_frei(struct ebenen **k)
{
	if (*k != NULL)
		free((*k)->p.d);
	free(*k);
	*k = NULL;
}

/* s[0..n) ohne Kommentare */
SCHNELL static void ohne_kommentare(struct puffer *a, const char *s, size_t n)
{
	size_t i, j, ab = 0;
	for (i = 0; i < n; i = j) {
		j = ueberspringen(s, n, i);
		if (j == i) {
			j++;
		} else if (s[i] == '/') {
			p_text(a, s + ab, i - ab);
			ab = j;
			if (a->n > 0 && a->d[a->n - 1] == '/')
				p_zeichen(a, ' '); /* kein neuer Kommentar */
		}
	}
	if (ab < n)
		p_text(a, s + ab, n - ab);
}

/* `<body style="--farbe: …">` (zoo.ch gibt so jeder Seite ihre Farben) geht
 * den Stylesheets vor. Bis <body> da ist, fragt es jedes Stück. */
static void wurzel_stil(void)
{
	const size_t max = 4096;
	char *t;
	if (stil_seite == seite_nr || (t = malloc(max)) == NULL)
		return;
	for (int body = 0; body < 2; body++) {
		uint32_t *const gelesen = body ? &stil_seite : &stil_html;
		if (*gelesen == seite_nr || !ns_wurzel_attribut(body, "style", 5, t, max))
			continue;
		*gelesen = seite_nr;
		if (strstr(t, "--") == NULL)
			continue;
		von_wurzel = true;
		sammeln(t, strlen(t), true);
		von_wurzel = false;
		for (const struct luecke *l = luecken; l != NULL; l = l->naechste)
			stil_spaet |= l->seite == seite_nr && l->eigen;
	}
	free(t);
}

static bool vorab;

/* Ein langer Text kommt auf einmal (<style>, aus dem Speicher) und geht in
 * Stücken durch: seine Eigenschaften zuerst, aus dem ganzen Text. Nur am
 * Anfang des Stylesheets `k`, denn später beginnt ein Stück aus dem Netz mitten
 * in einer Regel, und nur bis zum letzten `}`. NULL: fertig */
struct rest;
static struct rest **rest_von(const void *k);

void ns_css_vorab(const void *k, const char *s, size_t n)
{
	vorab = s != NULL && nochmal == NULL && *rest_von(k) == NULL && memchr(s, 0, n) == NULL;
	while (vorab && n > 0 && s[n - 1] != '}')
		n--;
	if (vorab) {
		wurzel_stil();
		sammeln(s, n, false);
	}
}

/* Ganzer Text: sammeln, einebnen (`k`: Stylesheet), var() ersetzen,
 * umschreiben. Ergebnis mit malloc (Aufrufer gibt frei) oder NULL (kein
 * Speicher). Ein zu grosses Stylesheet bleibt, wie es ist, ohne @-Regeln. */
static char *vorbereiten(const char *s, size_t n, struct ebenen **k, size_t *aus_n)
{
	struct puffer a = { 0 }, b = { 0 };
	if (nochmal == NULL && !vorab) {
		if (k != NULL)
			wurzel_stil();
		sammeln(s, n, k == NULL);
	}
	var_rest = 8 * n + (1u << 20);
	if (k == NULL) {
		ort.text = s;
		ort.text_n = n <= EIGEN_MAX ? n : 0;
		if (ort.text_n > 0 && el_klassen_n > 0 && enthaelt(s, n, "--"))
			klassen_angaben(&a);
		angaben_ersetzen(&a, s, n, false);
		ort.text_n = 0;
	} else {
		struct puffer c = { .grenze = 4 * n + (256u << 10) };
		const bool medium = *k != NULL && (*k)->medium;
		if (*k == NULL)
			*k = calloc(1, sizeof **k);
		ohne_kommentare(&a, s, n);
		sel_rest = 16 * n + (1u << 20);
		abwandeln_rest = 4 * n + (64u << 10);
		if (*k != NULL && !a.fehler)
			ebnen(*k, &c, a.d ? a.d : "", a.n);
		free(a.d);
		a = (struct puffer){ .fehler = *k == NULL || a.fehler || c.fehler };
		if (!a.fehler)
			regeln(&a, c.d ? c.d : "", c.n, medium);
		free(c.d);
	}
	if (a.fehler && k != NULL)
		ebenen_frei(k);
	b.fehler = a.fehler;
	if (!a.fehler)
		umschreiben(&b, a.d ? a.d : "", a.n);
	free(a.d);
	if (b.fehler) {
		free(b.d);
		return k != NULL ? fertig(s, n, aus_n) : NULL;
	}
	*aus_n = b.n;
	if (k == NULL)
		return b.d ? b.d : kopie("", 0);
	a.d = fertig(b.d ? b.d : "", b.n, aus_n);
	free(b.d);
	return a.d;
}

/* ------------------------------------------ Stücke je Stylesheet */

static struct rest {
	struct rest *naechster;
	const void *schluessel;
	struct puffer p;
	struct ebenen *k;
} *reste;

/* Wo der Rest von `k` hängt (NULL dort: noch keiner) */
static struct rest **rest_von(const void *k)
{
	struct rest **r = &reste;
	while (*r != NULL && (*r)->schluessel != k)
		r = &(*r)->naechster;
	return r;
}

static void rest_frei(struct rest **wo)
{
	struct rest *r = *wo;
	if (r == NULL)
		return;
	*wo = r->naechster;
	ebenen_frei(&r->k);
	free(r->p.d);
	free(r);
}

/* Ende der letzten vollständigen Regel in s[0..n): Stelle nach der „}“,
 * die auf die oberste Ebene zurückführt (sonst begänne das nächste Stück
 * mitten in einem @media-Block); gibt es keine und ist der Puffer schon
 * gross (64 KB), die letzte „}“ überhaupt. */
SCHNELL static size_t letzte_regel(const char *s, size_t n)
{
	size_t i = 0, ende0 = 0, ende = 0, tiefe = 0;
	while (i < n) {
		size_t j = ueberspringen(s, n, i);
		if (j != i) {
			/* unvollständiger Kommentar/Zeichenkette am Ende: nicht weiter */
			if (j >= n && !((s[i] == '/' && n >= 2 && s[n - 2] == '*' && s[n - 1] == '/') ||
			                ((s[i] == '"' || s[i] == '\'') && s[n - 1] == s[i] && n - 1 > i)))
				break;
			i = j;
			continue;
		}
		if (s[i] == '{') {
			tiefe++;
		} else if (s[i] == '}') {
			if (tiefe > 0)
				tiefe--;
			ende = i + 1;
			if (tiefe == 0)
				ende0 = i + 1;
		}
		i++;
	}
	return ende0 > 0 ? ende0 : (n > 64u * 1024u ? ende : 0);
}

/* Was ab hier fehlt, fehlt `k` */
static void luecke_an(const void *k)
{
	struct luecke **l = luecke_von(k);
	if ((dabei = nochmal) != NULL)
		return;
	if (*l == NULL && (*l = calloc(1, sizeof **l)) != NULL)
		(*l)->schluessel = k;
	if ((dabei = *l) != NULL)
		dabei->seite = seite_nr;
}

/* Ein Stück Stylesheet `k`: liefert vorbereiteten Text (malloc, `*aus_n`)
 * bis zur letzten vollständigen Regel; der Rest wartet. NULL und *aus_n = 0:
 * nichts weiterzugeben (auch ohne Speicher). */
char *ns_css_stueck(const void *k, const char *s, size_t n, size_t *aus_n)
{
	struct rest **wo = rest_von(k), *r = *wo;
	size_t ende;
	char *t;
	*aus_n = 0;
	if (r == NULL) {
		if ((r = calloc(1, sizeof *r)) == NULL)
			return NULL;
		r->schluessel = k;
		*wo = r;
	}
	ende = r->p.n;
	p_text(&r->p, s, n);
	if (r->p.fehler) {
		rest_frei(wo);
		return NULL;
	}
	saeubern(&r->p, ende);
	ende = letzte_regel(r->p.d, r->p.n);
	if (ende == 0)
		return NULL;
	luecke_an(k);
	t = vorbereiten(r->p.d, ende, &r->k, aus_n);
	dabei = NULL;
	memmove(r->p.d, r->p.d + ende, r->p.n - ende);
	r->p.n -= ende;
	r->p.d[r->p.n] = 0;
	return t;
}

/* Letztes Stück von `k` (Daten fertig): vorbereiteter Rest oder NULL
 * (*aus_n = 0: nichts übrig); gibt den Platz frei. */
char *ns_css_ende(const void *k, size_t *aus_n)
{
	struct rest **wo = rest_von(k), *r = *wo;
	char *t = NULL;
	*aus_n = 0;
	if (r != NULL && r->p.n > 0) {
		luecke_an(k);
		t = vorbereiten(r->p.d, r->p.n, &r->k, aus_n);
		dabei = NULL;
	}
	rest_frei(wo);
	return t;
}

/* Das Stylesheet `k` mit dem Text s[0..n) gehört zur Seite. Lag es von der
 * vorigen noch bereit, seine Eigenschaften sammeln. */
void ns_css_dabei(const void *k, const char *s, size_t n)
{
	struct luecke *l = *luecke_von(k);
	struct puffer p = { 0 };
	wurzel_stil();
	if (l == NULL || l->seite == seite_nr)
		return;
	l->seite = seite_nr;
	p_text(&p, s, n);
	if (!p.fehler) {
		saeubern(&p, 0);
		sammeln(p.d, p.n, false);
	}
	free(p.d);
}

/* Fehlte `k` eine Eigenschaft, die inzwischen da ist (oder jetzt aus dem
 * richtigen Design)? Dann gilt bis zum Aufruf
 * mit NULL alles, was gelesen wird, als sein Text. */
bool ns_css_nochmal(const void *k)
{
	struct luecke *l = k != NULL ? *luecke_von(k) : NULL;
	uint32_t i, j;
	nochmal = NULL;
	if (l != NULL && l->eigen && stil_spaet) {
		l->n = 0;
		nochmal = l;
		return true;
	}
	for (i = 0; l != NULL && vars != NULL && i < l->n; i++)
		for (j = l->namen[i] & (VAR_PLAETZE - 1); vars[j].name != NULL; j = (j + 1) & (VAR_PLAETZE - 1))
			if ((hash(vars[j].name, strlen(vars[j].name)) & ~FREMD) == (l->namen[i] & ~FREMD) && (l->namen[i] < FREMD || vars[j].vorrang != V_FREMD)) {
				l->n = 0;
				nochmal = l;
				return true;
			}
	return false;
}

/* Braucht ns_css_nochmal() (oder ns_css_dabei()) den Text von `k` vielleicht noch? */
bool ns_css_text_offen(const void *k)
{
	const struct luecke *l = *luecke_von(k);
	return l != NULL && (l->n > 0 || (l->eigen && stil_spaet) || l->seite != seite_nr);
}

/* Stylesheet `k` verworfen (Abbruch): Platz freigeben */
void ns_css_vergessen(const void *k)
{
	struct luecke **wo = luecke_von(k), *l = *wo;
	rest_frei(rest_von(k));
	if (l != NULL)
		*wo = l->naechste;
	free(l);
}

/* style-Attribut: ganzer Text auf einmal (NULL = unverändert nutzen) */
char *ns_css_inline(const char *s, size_t n, size_t *aus_n)
{
	if (memchr(s, 0, n) != NULL)
		return NULL;
	return vorbereiten(s, n, NULL, aus_n);
}

/* Neue Seite im Hauptfenster (Kopie von desktop/browser_window.c): die
 * eigenen Eigenschaften der vorigen Seite gelten nicht mehr. */
void ns_css_variablen_leeren(void)
{
	size_t i;
	seite_nr++;
	stil_spaet = false;
	rem_px = 16;
	schema = -1;
	schema_vorrang = 0;
	schublade = mittig = mittig_y = ganz_y = ns_css_svg = false;
	schublade_namen[0] = ausblender[0] = 0;
	schichten.n = 0;
	while (angaben != NULL) {
		struct angaben *g = angaben;
		angaben = g->vor;
		free(g);
	}
	for (i = 0; i < 64; i++)
		while (staemme[i] != NULL) {
			struct stamm *x = staemme[i];
			staemme[i] = x->naechster;
			free(x);
		}
	stamm_bytes = 0;
	setzer_leeren();
	if (vars == NULL)
		return;
	for (i = 0; i < VAR_PLAETZE; i++) {
		free(vars[i].name);
		free(vars[i].wert);
		vars[i].name = vars[i].wert = NULL;
	}
	vars_anzahl = 0;
	vars_bytes = 0;
}

/* Y3: umgeschriebene border-radius, box-shadow, Grid-Spalten und
 * verworfene Hilfseigenschaften (Tests, Protokoll) */
void ns_css_y3_stand(unsigned *radius_n, unsigned *schatten_n, unsigned *grid_n, unsigned *verworfen_n)
{
	*radius_n = y3_radius;
	*schatten_n = y3_schatten;
	*grid_n = y3_grid;
	*verworfen_n = y3_verworfen;
}

/* Zähler fürs Protokoll (Board: Zeile „ns_css“) und die Tests */
void ns_css_vorbereitung_stand(unsigned *variablen, unsigned *ersetzt, unsigned *unbekannt, unsigned *calc,
			       unsigned *farben, unsigned *logisch)
{
	*variablen = (unsigned)vars_anzahl;
	*ersetzt = vars_ersetzt;
	*unbekannt = vars_unbekannt;
	*calc = calc_gerechnet;
	*farben = farben_umgeschrieben;
	*logisch = logisch_umbenannt;
}
