/* ESP32-OS (Y1): Bilder erst laden, wenn sie in die Nähe der Sicht kommen
 * (<img loading="lazy">), und keine Bilder mehr laden, wenn der Heap des
 * Browsers knapp wird.
 *
 * Gemessen am Board (13.12., 20min.ch): Die dekodierten Bilder belegten nur
 * 9 KB, der Zwischenspeicher aber 4,5 MB nicht freigebbare Bilddateien –
 * NetSurf holt jedes <img> sofort, auch die 43 mit loading="lazy", und hält
 * die Dateien, solange die Seite sie nutzt. Mit 6,3 MB für Seite und Skripte
 * lief der Heap (10,6 MB) voll und die ganze Seite brach mit „zu wenig
 * Speicher“ ab.
 *
 * Jetzt (box_special.c, redraw.c, object.c als geprüfte Kopien, siehe
 * esp32/netsurf/build.rs):
 * - loading="lazy": das Bild wird gemerkt statt geholt; beim Zeichnen der
 *   Seite werden gemerkte Bilder geholt, die höchstens eine Bildschirmhöhe
 *   über oder unter der Sicht liegen (nach dem Zeichnen, über den Planer).
 * - Baut ein Skript die Seite um (c/neu_layout.c), gehört jeder Eintrag zu
 *   seinem Baum: Mit dem alten gehen nur dessen Bilder, und was er schon
 *   geholt hatte, holt der neue sofort (kein Flackern).
 * - Ist der Heap knapp (weniger als NS_BILD_RESERVE frei), werden keine
 *   Bilder mehr geholt: das Bild bleibt leer (wie ein fehlendes Bild, mit
 *   Alternativtext), die Seite selbst lädt weiter. Gemerkte Bilder werden
 *   beim nächsten Zeichnen erneut versucht.
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>

#include <dom/dom.h>

#include "utils/log.h"
#include "utils/nsurl.h"
#include "netsurf/misc.h"
#include "netsurf/content.h"
#include "content/content_protected.h"
#include "content/llcache.h"
#include "content/hlcache.h"
#include "desktop/gui_internal.h"
#include "netsurf/browser_window.h"
#include "desktop/browser_private.h"
#include <nsutils/time.h>
#include "html/html.h"
#include "html/private.h"
#include "html/object.h"
#include "html/box.h"
#include "html/box_inspect.h"
#include "meldung.h"

#ifdef ESP_PLATFORM
#include "esp_log.h"
#endif

/* netsurf/src/lib.rs: freier Platz im Heap des Browsers (64 Bit: unbegrenzt) */
size_t ns_programm_frei(void);
/* c/neu_layout.c */
bool ns_neu_layout_laeuft(html_content *htmlc);
bool ns_neu_layout_hatte(html_content *htmlc, nsurl *url);

#ifndef NS_BILD_RESERVE
#define NS_BILD_RESERVE (2u * 1024u * 1024u)
#endif

struct ns_spaet {
	struct ns_spaet *next;
	html_content *c;
	const void *baum;
	struct box *box;
	nsurl *url;
	content_type typen;
	bool hintergrund;
	bool faellig; /* in Reichweite, wird beim nächsten Planerlauf geholt */
	bool bereit;  /* `<svg>`: seine Datei ist da */
};

static struct ns_spaet *liste;
static const void *nur_baum; /* ns_spaet_vergessen: nur Einträge dieses Baums */
static unsigned ns_spaet_gemerkt, ns_spaet_geholt, ns_bild_ausgelassen;

/* `soll`, für Tests per Umgebung (NS_BILD_RESERVE_TEST, Byte) */
static size_t reserve(size_t soll)
{
	const char *e = getenv("NS_BILD_RESERVE_TEST");
	return e != NULL && e[0] != '\0' ? (size_t)strtoul(e, NULL, 10) : soll;
}

/* So viel lassen Bilder frei. Steht die Seite und läuft kein Skript, wächst
 * kaum noch etwas: Dann reicht die Hälfte. Lange Seiten (heise.de) werden bis
 * auf NS_KASTEN_RESERVE aufgebaut und zeigten sonst kein einziges Foto. */
static size_t bild_reserve(const html_content *c)
{
	return reserve(c->enable_scripting || c->layout == NULL ? NS_BILD_RESERVE : NS_BILD_RESERVE / 2);
}

/* Y2 (Board 13.12., Wikipedia „RISC-V“ ohne JavaScript): nach dem Layout
 * waren 2 MB frei, aber kein Block über 113 KB – beim Scrollen scheiterte
 * eine Belegung von 128 KB und der Kern beendete den Browser. Jetzt hält
 * der Browser eine Notreserve von NS_NOTRESERVE am Stück im Kern
 * (kern::sys::notreserve_anlegen): scheitert eine Belegung, gibt der Kern
 * sie frei und versucht es noch einmal. Der Browser merkt das hier (aus der
 * Ereignisschleife, c/flaeche_esp32os.c), leert den Zwischenspeicher, holt
 * keine Bilder mehr und kürzt weiteres HTML (c/abruf.c), bis die Reserve
 * wieder angelegt ist. */
#ifndef NS_NOTRESERVE
#define NS_NOTRESERVE (512u * 1024u)
#endif
bool ns_notreserve_anlegen(size_t groesse); /* netsurf/src/lib.rs */
unsigned ns_notreserve_benutzt(void);

/* Mitten in langer Arbeit (Seite lesen, Kästen bauen, anordnen) gerufen,
 * damit das Kreuz sofort wirkt; die Fläche des Kerns trägt sich ein
 * (c/flaeche_esp32os.c) */
void (*ns_zwischen)(void);
bool ns_geht_zu; /* Kreuz getippt, das Fenster ist schon weg */
void ns_zwischendurch(void);
void ns_zwischendurch(void)
{
#ifndef ESP_PLATFORM
	/* Test desktop/tests/browser_kreuz.rs: so langsam wie am Board */
	static int bremse = -1;
	static unsigned n;
	if (bremse < 0)
		bremse = getenv("NS_BREMSE") != NULL;
	if (bremse && ++n % 4 == 0) {
		uint64_t ab, jetzt;
		nsu_getmonotonic_ms(&ab);
		do
			nsu_getmonotonic_ms(&jetzt);
		while (jetzt == ab);
	}
#endif
	if (ns_zwischen != NULL)
		ns_zwischen();
}

static bool reserve_da = true; /* bis zum ersten Takt: nichts bremsen */
static unsigned reserve_gesehen, reserve_runde;

void ns_notreserve_takt(void)
{
	unsigned b = ns_notreserve_benutzt();
	if (b != reserve_gesehen) {
		reserve_gesehen = b;
		reserve_da = false;
		reserve_runde = 0;
		NSLOG(netsurf, WARNING, "Notreserve gebraucht (%u-mal) – Zwischenspeicher geleert", b);
#ifdef ESP_PLATFORM
		ESP_LOGW("ns_speicher", "Notreserve gebraucht (%u-mal) – Zwischenspeicher geleert", b);
#endif
		llcache_clean(true);
	}
	/* anlegen: beim ersten Takt und nach einer Benutzung (dann nicht in
	 * jeder Runde, die Suche nach dem Block kostet) */
	if (!reserve_da || reserve_runde == 0) {
		if ((reserve_runde++ % 64) == 0)
			reserve_da = ns_notreserve_anlegen(NS_NOTRESERVE);
	}
}

/* false, solange die Reserve nach einer Benutzung fehlt */
bool ns_notreserve_da(void)
{
	return reserve_da;
}

void ns_llcache_quelle_weg(const struct llcache_handle *h); /* llcache.c-Kopie */

/* Den Text von HTML und Stylesheets hergeben, sobald sie ausgewertet sind */
static void quellen_weg(html_content *c, bool html)
{
	unsigned i;
	if (html)
		ns_llcache_quelle_weg(c->base.llcache);
	/* Vor der ersten Auswahl liest html_css.c die Stylesheets vielleicht noch
	 * einmal (ns_css_nachholen) */
	if (c->select_ctx == NULL)
		return;
	for (i = 0; i < c->stylesheet_count; i++)
		if (c->stylesheets[i].sheet != NULL && content_get_status(c->stylesheets[i].sheet) == CONTENT_STATUS_DONE)
			ns_llcache_quelle_weg(content_get_llcache_handle(hlcache_handle_get_content(c->stylesheets[i].sheet)));
}

/* Ein Stylesheet ist fertig gelesen (html_css.c-Kopie). Wird es eng, gehen die
 * Texte der fertigen: github.com hielt 1,9 MB davon fest, während die letzten
 * Stylesheets keinen Platz mehr fanden, und stand ohne Gestaltung da. Was
 * ns_css_nachholen noch einmal lesen will, bleibt länger. */
#ifndef NS_STIL_TEXTE
#define NS_STIL_TEXTE (2u * 1024u * 1024u)
#endif
bool ns_css_text_noetig(struct content *c); /* css_inhalt.c */
void ns_stil_texte_weg(html_content *c);
void ns_stil_texte_weg(html_content *c)
{
	const char *e = getenv("NS_STIL_TEXTE_TEST");
	const size_t soll = e != NULL && e[0] != '\0' ? (size_t)strtoul(e, NULL, 10) : NS_STIL_TEXTE;
	unsigned i, runde;
	for (runde = 0; runde < 2; runde++)
		for (i = 0; i < c->stylesheet_count && ns_programm_frei() < soll >> runde; i++) {
			struct hlcache_handle *h = c->stylesheets[i].sheet;
			if (h == NULL || content_get_type(h) != CONTENT_CSS || content_get_status(h) != CONTENT_STATUS_DONE ||
			    (runde == 0 && ns_css_text_noetig(hlcache_handle_get_content(h))))
				continue;
			ns_llcache_quelle_weg(content_get_llcache_handle(hlcache_handle_get_content(h)));
		}
}

/* Text von `h`, wenn er weg kann; `weg`: hergeben */
static size_t text_von(const struct llcache_handle *h, const uint8_t *nicht, bool weg)
{
	size_t n = 0;
	const uint8_t *t = h != NULL ? llcache_handle_get_source_data(h, &n) : NULL;
	if (t == NULL || t == nicht)
		return 0;
	if (weg)
		ns_llcache_quelle_weg(h);
	return n;
}

/* JavaScript bekommt keinen Speicher mehr (c/js_quickjs.c). Bevor die Seite
 * ohne JavaScript neu lädt, gehen die Texte, die niemand mehr liest: gelaufene
 * Skripte, fertige Stylesheets, zuletzt die Seite selbst. Auf zkb.ch sind das
 * 2 MB. Reicht auch das nicht für `soll` freie Bytes, bleibt alles liegen; das
 * Neuladen braucht es dann. `nicht`: Skript, das gerade gelesen wird. */
bool ns_texte_weg(html_content *c, size_t soll, const uint8_t *nicht);
bool ns_texte_weg(html_content *c, size_t soll, const uint8_t *nicht)
{
	size_t da = ns_programm_frei();
	unsigned i, runde;
	for (runde = 0; runde < 2; runde++) {
		const bool weg = runde == 1;
		for (i = 0; i < c->scripts_count && !(weg && ns_programm_frei() >= soll); i++) {
			const struct html_script *s = &c->scripts[i];
			if (s->type != HTML_SCRIPT_INLINE && s->already_started && s->data.handle != NULL &&
			    content_get_status(s->data.handle) == CONTENT_STATUS_DONE &&
			    content_count_users(hlcache_handle_get_content(s->data.handle)) == 1) /* sonst braucht ihn noch jemand */
				da += text_von(content_get_llcache_handle(hlcache_handle_get_content(s->data.handle)), nicht, weg);
		}
		for (i = 0; i < c->stylesheet_count && !(weg && ns_programm_frei() >= soll); i++) {
			struct hlcache_handle *h = c->stylesheets[i].sheet;
			if (h != NULL && content_get_type(h) == CONTENT_CSS && content_get_status(h) == CONTENT_STATUS_DONE &&
			    content_count_users(hlcache_handle_get_content(h)) == 1 && !ns_css_text_noetig(hlcache_handle_get_content(h)))
				da += text_von(content_get_llcache_handle(hlcache_handle_get_content(h)), nicht, weg);
		}
		/* (solange der Parser läuft, liest er darin) */
		if (c->parse_completed && !(weg && ns_programm_frei() >= soll))
			da += text_von(c->base.llcache, nicht, weg);
		if (!weg && da < soll)
			return false;
	}
	return ns_programm_frei() >= soll;
}

bool ns_bild_datei_weg(struct content *c);         /* c/bild.c */
bool ns_bild_liegt(const struct content *c);       /* image_cache.c-Kopie */

/* Was zuletzt von `sicht_c` gezeichnet wurde (Koordinaten der Seite) */
static html_content *sicht_c;
static int sicht_oben, sicht_unten, sicht_links, sicht_rechts;
static unsigned abgelegt; /* Bilder, deren Datei fort ist (mindestens) */

/* Liegt der Kasten höchstens `rand` Punkte neben der Sicht? Auch seitlich: In
 * einer Bilderreihe zum Schieben (chefkoch.de) sind die meisten nicht zu sehen */
static bool in_reichweite(struct box *box, int rand)
{
	int x, y;
	box_coords(box, &x, &y);
	return y + box->height + box->padding[BOTTOM] >= sicht_oben - rand && y <= sicht_unten + rand &&
	       (int64_t)x + box->width + box->padding[RIGHT] >= sicht_links - rand && x <= sicht_rechts + rand;
}

/* Das Bild von `o`, wenn sein Kasten es zeigt; sonst NULL */
static struct content *bild_von(const struct content_html_object *o)
{
	if (o->box == NULL || o->content == NULL || (o->background ? o->box->background : o->box->object) != o->content)
		return NULL;
	return hlcache_handle_get_content(o->content);
}

/* Dateien der Bilder hergeben, die weiter als zwei Bildschirme weg sind. Kommt
 * ihr Kasten wieder in die Nähe, holt ns_spaet_pruefen sie neu; bis dahin
 * behält er seine Grösse. */
static void ferne_weg(html_content *c)
{
	const int fern = 2 * (c->base.available_height > 200 ? c->base.available_height : 200);
	struct content_html_object *o, *p;
	if (c != sicht_c || c->layout == NULL || ns_neu_layout_laeuft(c))
		return;
	for (o = c->object_list; o != NULL; o = o->next) {
		struct content *b = bild_von(o);
		if (b == NULL || in_reichweite(o->box, fern))
			continue;
		/* (dasselbe Bild noch einmal in der Nähe) */
		for (p = c->object_list; p != NULL; p = p->next)
			if (p != o && bild_von(p) == b && in_reichweite(p->box, fern))
				break;
		if (p == NULL && ns_bild_datei_weg(b))
			abgelegt++;
	}
}

/* So viel braucht ein Bild, das gerade geladen wird, im Mittel */
#define NS_BILD_UNTERWEGS (96u * 1024u)

static bool zu_wenig(html_content *c)
{
	size_t soll = bild_reserve(c);
	struct content_html_object *o;
	for (o = c->object_list; o != NULL; o = o->next)
		if (o->content != NULL && content_get_status(o->content) != CONTENT_STATUS_DONE)
			soll += NS_BILD_UNTERWEGS;
	return ns_programm_frei() < soll || !reserve_da;
}

/* Bevor ein Bild warten muss, geht dieser Text, dann gehen die Dateien ferner
 * Bilder: Am Guition fehlten auf zvv.ch alle Bilder, während der Browser
 * 2,4 MB davon festhielt. */
bool ns_bild_speicher_knapp(html_content *c)
{
	bool knapp = zu_wenig(c);
	if (knapp && c->parse_completed) {
		quellen_weg(c, true);
		knapp = zu_wenig(c);
	}
	if (knapp) {
		ferne_weg(c);
		knapp = zu_wenig(c);
	}
	if (knapp)
		ns_bild_ausgelassen++;
	return knapp;
}

/* Ein `<svg>` aus der Seite lädt nichts nach und braucht wenig: Das Logo (uzh.ch)
 * soll nicht fehlen, weil Fotos den Platz füllen. Die Notreserve bleibt. */
bool ns_svg_speicher_knapp(html_content *c)
{
	return ns_bild_speicher_knapp(c) && (ns_programm_frei() < reserve(NS_BILD_RESERVE / 4) || !reserve_da);
}

/* Reicht der Speicher ohne JavaScript nicht für die Kästen der ganzen Seite,
 * endet sie dort (box_construct.c-Kopie): Bis hier ist sie lesbar. Vorher
 * scheiterte sie ganz und lud, um die Hälfte gekürzt, noch einmal („Schweiz“
 * am Waveshare: lesbar nach 16 s). Layout, Zeichnen und die ersten Bilder
 * brauchen NS_KASTEN_RESERVE, eine kleine Seite weniger. Nicht beim Umbau:
 * Sonst fehlte danach etwas, was schon da war. Und nie vor
 * NS_KASTEN_MINDESTENS Elementen (`n`): War der Speicher schon vorher knapp,
 * stünde sonst gar nichts da. */
#ifndef NS_KASTEN_RESERVE
#define NS_KASTEN_RESERVE (1536u * 1024u)
#endif
#define NS_KASTEN_MINDESTENS 300u
bool ns_kasten_voll(html_content *c, unsigned n);
bool ns_alte_seite_weg(nsurl *u); /* c/tabs.c */
void ns_hlcache_leeren(void); /* hlcache.c-Kopie: Inhalte ohne Nutzer */

bool ns_kasten_voll(html_content *c, unsigned n)
{
	const char *e = getenv("NS_KASTEN_RESERVE_TEST");
	const size_t soll = e != NULL && e[0] != '\0' ? (size_t)strtoul(e, NULL, 10) :
			    n < 1024 ? NS_KASTEN_RESERVE - (1024 - n) * 1024 : NS_KASTEN_RESERVE;
	if (c->enable_scripting || c->layout != NULL || ns_programm_frei() >= soll)
		return false;
	if (ns_alte_seite_weg(content_get_url(&c->base)) && ns_programm_frei() >= soll)
		return false;
	ns_hlcache_leeren();
	llcache_clean(true);
	ns_llcache_quelle_weg(c->base.llcache);
	if (ns_programm_frei() < soll)
		quellen_weg(c, false);
	if (ns_programm_frei() >= soll || n < NS_KASTEN_MINDESTENS)
		return false;
	ns_meldung_abgeschnitten(NS_MELDUNG_ANFANG);
	return true;
}

/* Attribut `name`; NULL: keines oder leer */
static dom_string *attribut(dom_node *n, const char *name)
{
	dom_string *k = NULL, *w = NULL;
	if (dom_string_create((const uint8_t *)name, strlen(name), &k) != DOM_NO_ERR)
		return NULL;
	if (dom_element_get_attribute(n, k, &w) == DOM_NO_ERR && w != NULL && dom_string_byte_length(w) == 0) {
		dom_string_unref(w);
		w = NULL;
	}
	dom_string_unref(k);
	return w;
}

/* Steht `text` im Attribut `name`? */
static bool attribut_hat(dom_node *n, const char *name, const char *text)
{
	dom_string *w = attribut(n, name);
	bool hat = w != NULL && strcasestr(dom_string_data(w), text) != NULL;
	if (w != NULL)
		dom_string_unref(w);
	return hat;
}

/* <img loading="lazy">, oder ein Skript setzte das Bild erst beim Rollen ein? */
bool ns_spaet_attribut(dom_node *n)
{
	return attribut_hat(n, "loading", "lazy") || attribut_hat(n, "data-src", "");
}

/* Eine Adresse aus `srcset`: die kleinste ab `ab` Punkten Breite, sonst die
 * breiteste; ohne Breiten (`1x, 2x`) die erste. Mit `statt` nur, wenn diese
 * Adresse in der Liste breiter als 1000 Punkte ist. */
static dom_string *aus_satz(dom_node *n, const char *name, int ab, dom_string *statt)
{
	dom_string *satz = attribut(n, name), *neu = NULL;
	const char *p, *gut = NULL;
	size_t laenge = 0;
	int breite = 0;
	bool gross = statt == NULL;
	if (satz == NULL)
		return NULL;
	for (p = dom_string_data(satz); *(p += strspn(p, " \t\r\n,")) != '\0'; ) {
		const char *u = p;
		size_t l = strcspn(p, " \t\r\n");
		int b = 0;
		p += l;
		if (u[l - 1] == ',') {
			l--;
		} else {
			size_t m = strcspn(p, ",");
			b = m > 0 && memchr(p, 'w', m) != NULL ? atoi(p) : 0;
			p += m;
		}
		gross = gross || (b > 1000 && l == dom_string_byte_length(statt) && memcmp(u, dom_string_data(statt), l) == 0);
		if (gut == NULL || (b > breite ? breite < ab : b >= ab)) {
			gut = u;
			laenge = l;
			breite = b;
		}
	}
	if (gut != NULL && gross && dom_string_create((const uint8_t *)gut, laenge, &neu) != DOM_NO_ERR)
		neu = NULL;
	dom_string_unref(satz);
	return neu;
}

bool ns_medien_schirm(const char *media); /* c/css_vorbereitung.c */

/* Das <source> vor `n` in <picture>; gibt `n` frei */
static dom_node *quelle_davor(dom_node *n)
{
	while (n != NULL) {
		dom_node_type art = DOM_NODE_TYPE_COUNT;
		dom_string *name = NULL;
		dom_node *davor = NULL;
		bool quelle;
		if (dom_node_get_previous_sibling(n, &davor) == DOM_NO_ERR && davor == NULL)
			dom_node_get_parent_node(n, &davor);
		dom_node_unref(n);
		n = davor;
		if (n == NULL || dom_node_get_node_type(n, &art) != DOM_NO_ERR || art != DOM_ELEMENT_NODE)
			continue;
		quelle = dom_node_get_node_name(n, &name) == DOM_NO_ERR && name != NULL && strcasecmp(dom_string_data(name), "source") == 0;
		if (name != NULL)
			dom_string_unref(name);
		if (quelle)
			return n;
		dom_node_unref(n);
		return NULL;
	}
	return NULL;
}

/* K264: `<video poster>` zeigt sein Vorschaubild */
bool ns_ist_video(dom_node *n);
bool ns_ist_video(dom_node *n)
{
	dom_string *name = NULL, *bild;
	const bool video = dom_node_get_node_name(n, &name) == DOM_NO_ERR && name != NULL && strcasecmp(dom_string_data(name), "video") == 0;
	bool da = false;
	if (name != NULL)
		dom_string_unref(name);
	if (video && (bild = attribut(n, "poster")) != NULL) {
		da = dom_string_byte_length(bild) > 0;
		dom_string_unref(bild);
	}
	return da;
}

/* Adresse des Bilds an <img>. Fehlt `src` oder ist es nur ein Platzhalter
 * (`data:`), steht sie in `srcset`, in `data-src` (ein Skript setzte sie beim
 * Rollen ein) oder am ersten passenden <source> (<picture>). */
dom_string *ns_bildadresse(dom_node *n);
dom_string *ns_bildadresse(dom_node *n)
{
	dom_string *src, *w;
	dom_node *q;
	if (ns_ist_video(n))
		return attribut(n, "poster");
	src = attribut(n, "src");
	if (src != NULL && strncasecmp(dom_string_data(src), "data:", 5) != 0) {
		/* Next.js und Nuxt nennen dort die grösste (3840 Punkte) */
		if ((w = aus_satz(n, "srcset", 640, src)) == NULL)
			return src;
		dom_string_unref(src);
		return w;
	}
	if ((w = aus_satz(n, "srcset", 480, NULL)) == NULL && (w = aus_satz(n, "data-srcset", 480, NULL)) == NULL)
		w = attribut(n, "data-src");
	for (q = quelle_davor(dom_node_ref(n)); q != NULL; q = quelle_davor(q)) {
		dom_string *media = attribut(q, "media"), *s = NULL;
		if ((media == NULL || ns_medien_schirm(dom_string_data(media))) && !attribut_hat(q, "type", "avif") &&
		    !attribut_hat(q, "type", "jxl") && (s = aus_satz(q, "srcset", 480, NULL)) == NULL)
			s = aus_satz(q, "data-srcset", 480, NULL);
		if (media != NULL)
			dom_string_unref(media);
		if (s != NULL && w != NULL)
			dom_string_unref(w);
		w = s != NULL ? s : w;
	}
	if (w == NULL)
		return src;
	if (src != NULL)
		dom_string_unref(src);
	return w;
}

/* c/svg.c */
bool ns_svg_in_seite(dom_node *n, html_content *c, struct box *box, bool *kinder);
void ns_sammlungen_weg(html_content *c);

/* Bild für später merken; false nur bei Speichermangel (wie html_fetch_object).
 * CONTENT_NONE: ein `<svg>`, das auf die Datei `url` wartet (ns_spaet_da) */
bool ns_spaet_merken(html_content *c, struct box *box, nsurl *url, content_type typen)
{
	struct ns_spaet *s;
	if (typen != CONTENT_NONE && ns_neu_layout_hatte(c, url) && !ns_bild_speicher_knapp(c))
		return html_fetch_object(c, url, box, typen, false);
	s = calloc(1, sizeof *s);
	if (s == NULL)
		return false;
	s->c = c;
	s->baum = c->bctx;
	s->box = box;
	s->url = nsurl_ref(url);
	s->typen = typen;
	s->next = liste;
	liste = s;
	ns_spaet_gemerkt++;
	return true;
}

/* Bilder in Reichweite, deren Datei fort ist, zum Holen vormerken. Das alte
 * bleibt im Kasten, bis das neue da ist (html_object_done), und geht dann. */
static bool abgelegte_pruefen(html_content *c, int rand)
{
	struct content_html_object *o;
	bool neu = false;
	size_t n;
	for (o = c->object_list; o != NULL; o = o->next) {
		struct content *b = bild_von(o);
		if (b == NULL || o->permitted_types == CONTENT_NONE || content_get_type(o->content) != CONTENT_IMAGE ||
		    content_get_status(o->content) != CONTENT_STATUS_DONE || content__get_source_data(b, &n) != NULL ||
		    ns_bild_liegt(b) || !in_reichweite(o->box, rand))
			continue;
		if (!ns_spaet_merken(c, o->box, content_get_url(b), o->permitted_types))
			break;
		liste->hintergrund = o->background;
		liste->faellig = neu = true;
		o->permitted_types = CONTENT_NONE;
	}
	return neu;
}

/* … und die, für die ein neues da ist */
static void ersetzte_weg(html_content *c)
{
	struct content_html_object *o;
	for (o = c->object_list; o != NULL; o = o->next)
		if (o->permitted_types == CONTENT_NONE && o->content != NULL && bild_von(o) == NULL) {
			hlcache_handle_release(o->content);
			o->content = NULL;
		}
}

/* War der Speicher knapp, versucht es ns_spaet_laden jede Sekunde wieder: Ist
 * die Seite fertig, zeichnet nichts mehr, und das Bild bliebe leer. */
#define NS_SPAET_VERSUCHE 10

void ns_meldung_bilder_fehlen(struct gui_window *gw); /* c/meldung.c */
bool ns_ohne_js_fuer_bilder(struct browser_window *bw, html_content *c); /* c/ohne_js.c */
/* für diese Seite: Versuche ohne Erfolg, schon gemeldet */
static unsigned versuche;
static bool gemeldet;

static void ns_spaet_laden(void *p)
{
	html_content *c = p;
	struct ns_spaet **z = &liste;
	bool offen = false, knapp[2] = { false, false };
	const bool umbau = ns_neu_layout_laeuft(c);
	if (abgelegt > 0 && !ns_neu_layout_laeuft(c))
		ersetzte_weg(c);
	while (*z != NULL) {
		struct ns_spaet *s = *z;
		if (s->c != c || !s->faellig) {
			z = &s->next;
			continue;
		}
		const bool svg = s->typen == CONTENT_NONE;
		knapp[svg] = knapp[svg] || (!umbau && (svg ? ns_svg_speicher_knapp(c) : ns_bild_speicher_knapp(c)));
		/* (im Umbau käme es in die Liste des neuen Baums) */
		if (umbau || knapp[svg]) {
			/* bleibt gemerkt, spätestens das nächste Zeichnen versucht es wieder */
			s->faellig = !umbau && versuche < NS_SPAET_VERSUCHE;
			offen |= s->faellig;
			z = &s->next;
			continue;
		}
		versuche = 0;
		*z = s->next;
		ns_spaet_geholt++;
		if (!(svg ? ns_svg_in_seite(s->box->node, c, s->box, &(bool){ false }) :
						 html_fetch_object(c, s->url, s->box, s->typen, s->hintergrund)))
			NSLOG(netsurf, WARNING, "spätes Bild nicht geholt: %s", nsurl_access(s->url));
		nsurl_unref(s->url);
		free(s);
	}
	versuche = offen ? versuche + 1 : 0;
	if (offen)
		guit->misc->schedule(1000, ns_spaet_laden, c);
	/* Drei Sekunden lang kein Platz: Der gehört den Skripten, und das bleibt so */
	if (versuche == 3 && c->enable_scripting && c->bw != NULL && !gemeldet) {
		struct browser_window *bw = browser_window_get_root(c->bw);
		gemeldet = true;
		if (bw != NULL && bw->window != NULL && !ns_ohne_js_fuer_bilder(bw, c))
			ns_meldung_bilder_fehlen(bw->window);
	}
}

/* Die Datei `url` ist da: Wer auf sie wartete, kommt an die Reihe */
void ns_spaet_da(html_content *c, nsurl *url);
void ns_spaet_da(html_content *c, nsurl *url)
{
	struct ns_spaet *s;
	for (s = liste; s != NULL; s = s->next)
		if (s->c == c && s->typen == CONTENT_NONE && nsurl_compare(s->url, url, NSURL_COMPLETE))
			s->faellig = s->bereit = true;
	guit->misc->schedule(0, ns_spaet_laden, c);
}

/* Reichte der Speicher für ein Bild in Sicht nicht (c/bild.c), zeichnet nach
 * dem Laden nichts mehr, auch wenn seither viel frei wurde: selbst nachsehen */
static size_t fehlte_bei; /* freie Bytes damals, 0: es fehlte keines */
static unsigned fehlte_runde;

static void ns_spaet_nochmals(void *p)
{
	html_content *c = p;
	if (fehlte_bei == 0)
		return;
	if (c == sicht_c && ns_programm_frei() >= fehlte_bei + 256 * 1024) {
		fehlte_bei = 0;
		content__request_redraw(&c->base, 0, sicht_oben, c->base.width, sicht_unten - sicht_oben);
	} else if (++fehlte_runde < NS_SPAET_VERSUCHE) {
		guit->misc->schedule(1000, ns_spaet_nochmals, c);
	}
}

void ns_bild_fehlte(void);
void ns_bild_fehlte(void)
{
	fehlte_bei = ns_programm_frei();
	fehlte_runde = 0;
	if (sicht_c != NULL)
		guit->misc->schedule(500, ns_spaet_nochmals, sicht_c);
}

/* Beim Zeichnen von `c`: gemerkte Bilder in Reichweite der Sicht holen */
void ns_spaet_pruefen(html_content *c, const struct content_redraw_data *data, const struct rect *clip)
{
	struct ns_spaet *s;
	bool neu = false;
	float scale = data->scale > 0 ? data->scale : 1;
	int oben = (int)(clip->y0 / scale) - data->y;
	int unten = (int)(clip->y1 / scale) - data->y;
	int rand = unten - oben;
	if (rand < 200)
		rand = 200;
	if (ns_neu_layout_laeuft(c))
		return;
	sicht_c = c;
	sicht_oben = oben;
	sicht_unten = unten;
	/* (seitlich die ganze Breite: Neu gezeichnet wird oft nur ein Stück) */
	sicht_links = (int)(clip->x0 > 0 ? 0 : clip->x0 / scale) - data->x;
	sicht_rechts = (int)(clip->x1 / scale) - data->x;
	if (sicht_rechts < c->base.available_width - data->x)
		sicht_rechts = c->base.available_width - data->x;
	/* Gleich braucht das Auspacken Platz für ein Bild samt Arbeitsspeicher */
	if (ns_programm_frei() < bild_reserve(c) + 1024 * 1024) {
		static uint64_t zuletzt;
		uint64_t jetzt;
		nsu_getmonotonic_ms(&jetzt);
		if (jetzt - zuletzt > 250) {
			zuletzt = jetzt;
			if (c->parse_completed)
				quellen_weg(c, true);
			ferne_weg(c);
		}
	}
	if (abgelegt > 0)
		neu = abgelegte_pruefen(c, rand);
	for (s = liste; s != NULL; s = s->next)
		if (s->c == c && !s->faellig && (s->typen != CONTENT_NONE || s->bereit) && in_reichweite(s->box, rand))
			s->faellig = neu = true;
	if (neu)
		guit->misc->schedule(0, ns_spaet_laden, c);
}

static void ns_spaet_umbrechen(void *p)
{
	html_content *c = p;
	/* (im Umbau: der bricht am Ende selbst um) */
	if (!ns_neu_layout_laeuft(c))
		content__reformat(&c->base, false, c->base.available_width, c->base.available_height);
}

/* NetSurf bricht kurz nach dem letzten Umbruch nicht gleich wieder um. Beim
 * Laden holt es das am Ende nach, bei der fertigen Seite nie: Bilder ohne
 * feste Höhe blieben leer. Darum in `ms` nachholen (html/object.c). */
void ns_spaet_umbruch(html_content *c, uint64_t ms)
{
	guit->misc->schedule((int)ms + 1, ns_spaet_umbrechen, c);
}

/* Objekte von `c` werden freigegeben (Seite zu, neu geladen): alles
 * Gemerkte vergessen */
void ns_spaet_vergessen(html_content *c)
{
	struct ns_spaet **z = &liste;
	if (sicht_c == c)
		sicht_c = NULL;
	if (nur_baum == NULL) {
		gemeldet = false;
		versuche = 0;
		guit->misc->schedule(-1, ns_spaet_laden, c);
		guit->misc->schedule(-1, ns_spaet_nochmals, c);
		guit->misc->schedule(-1, ns_spaet_umbrechen, c);
		ns_sammlungen_weg(c);
	}
	while (*z != NULL) {
		struct ns_spaet *s = *z;
		if (s->c == c && (nur_baum == NULL || nur_baum == s->baum)) {
			*z = s->next;
			nsurl_unref(s->url);
			free(s);
		} else {
			z = &s->next;
		}
	}
}

/* … bis zum nächsten Aufruf nur die des Baums `baum` (NULL: alle) */
void ns_spaet_nur(const void *baum)
{
	nur_baum = baum;
}

/* Messwerte für Tests und Board-Log: gemerkt, geholt, wegen knappen
 * Speichers ausgelassen */
void ns_spaet_stand(uint32_t *gemerkt, uint32_t *geholt, uint32_t *ausgelassen)
{
	*gemerkt = ns_spaet_gemerkt;
	*geholt = ns_spaet_geholt;
	*ausgelassen = ns_bild_ausgelassen;
}
