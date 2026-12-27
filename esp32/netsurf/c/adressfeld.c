/* ESP32-OS, Browser: das Adressfeld in der Werkzeugleiste.
 *
 * Der erste Tipp markiert die ganze Adresse (Touch: Ziehen markiert hier
 * nichts, die Bildschirmtastatur hat keine Ende-Taste): Das erste Zeichen
 * ersetzt sie, ein zweiter Tipp setzt die Schreibmarke hinein. Wer woanders
 * hintippt, findet die Adresse der Seite wieder vor. */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <libnsfb.h>
#include <libnsfb_event.h>

#include "utils/nsurl.h"
#include "netsurf/browser_window.h"
#include "netsurf/clipboard.h"
#include "desktop/gui_internal.h"

#include "framebuffer/gui.h"
#include "framebuffer/fbtk.h"
#include "widget.h"

#include "aussehen.h"
#include "meldung.h"

static fbtk_widget_t *feld; /* in dem gerade getippt wird */
static char *vorher;        /* seine Adresse */
static bool markiert, erster_tipp;
static fbtk_callback klick_alt, verlassen_alt;

/* Ist alles im Feld `w` markiert? */
bool ns_adresse_markiert(fbtk_widget_t *w)
{
	return markiert && w == feld;
}

/* Taste im markierten Feld: Ein Zeichen und die Rücktaste ersetzen alles,
 * die Pfeile gehen an ein Ende. */
void ns_adresse_taste(fbtk_widget_t *w, bool ersetzt, bool anfang)
{
	markiert = false;
	if (ersetzt) {
		w->u.text.text[0] = '\0';
		w->u.text.len = w->u.text.width = 0;
	}
	w->u.text.idx = anfang ? 0 : w->u.text.len;
}

static void fertig(void)
{
	free(vorher);
	vorher = NULL;
	feld = NULL;
	markiert = false;
}

/* Eingabetaste: Die neue Adresse gilt */
void ns_adresse_fertig(void)
{
	fertig();
}

/* Nicht weiter tippen: Die Adresse der Seite steht wieder da */
void ns_adresse_abbrechen(void)
{
	fbtk_widget_t *w = feld;
	char *t = vorher;
	if (w == NULL)
		return;
	vorher = NULL;
	fertig();
	fbtk_set_caret(w, false, 0, 0, 0, NULL);
	fbtk_set_text(w, t);
	fbtk_request_redraw(w);
	free(t);
}

/* Das Feld `w` gibt es gleich nicht mehr */
void ns_adresse_weg(fbtk_widget_t *w)
{
	if (w != NULL && w == feld)
		ns_adresse_abbrechen();
}

/* Die Seite hat jetzt diese Adresse. Wer gerade tippt, tippt weiter. */
void ns_adresse_setzen(fbtk_widget_t *w, const char *adresse)
{
	int x, y, h;
	if (w != NULL && w == feld) {
		free(vorher);
		vorher = strdup(adresse);
		return;
	}
	fbtk_set_text(w, adresse);
	if (fbtk_get_caret(w, &x, &y, &h))
		fbtk_set_caret(w, false, 0, 0, 0, NULL);
}

static int klick(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	bool unten = cbi->event->type == NSFB_EVENT_KEY_DOWN;
	if (cbi->event->value.keycode != NSFB_KEY_MOUSE_1)
		return 0;
	if (unten && w != feld) {
		ns_adresse_abbrechen();
		feld = w;
		vorher = strdup(w->u.text.text != NULL ? w->u.text.text : "");
		markiert = w->u.text.len > 0;
		erster_tipp = true;
	} else if (unten) {
		markiert = erster_tipp = false;
	} else if (erster_tipp) {
		/* das Loslassen dazu */
		return 0;
	}
	return klick_alt(w, cbi);
}

static int verlassen(fbtk_widget_t *w, fbtk_callback_info *cbi)
{
	verlassen_alt(w, cbi);
	if (w == feld)
		ns_adresse_abbrechen();
	return 0;
}

/* gui.c-Kopie: neues Adressfeld */
void ns_adresse_anlegen(fbtk_widget_t *w)
{
	klick_alt = fbtk_set_handler(w, FBTK_CBT_CLICK, klick, NULL);
	verlassen_alt = fbtk_set_handler(w, FBTK_CBT_STRIP_FOCUS, verlassen, NULL);
}

/* Adresse der Seite in die Zwischenablage (Menü) */
void ns_adresse_kopieren(struct gui_window *gw)
{
	nsurl *u = ns_seite_adresse(gw->bw);
	const char *t = u != NULL ? ns_adresse_zeigen(nsurl_access(u)) : "";
	guit->clipboard->set((char *)t, strlen(t), NULL, 0);
	ns_meldung_kurz(gw, ns_deutsch() ? "Adresse kopiert" : "Address copied");
}
