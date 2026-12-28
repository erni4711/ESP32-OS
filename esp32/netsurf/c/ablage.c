/* ESP32-OS (B8): Zwischenablage des Browsers = Zwischenablage des Systems
 * (Funktion 54 über netsurf/src/lib.rs). Kopierter Text aus Webseiten ist
 * damit auch in anderen Programmen da, und Einfügen in Formularfelder holt
 * den letzten Text des Systems. Ersetzt framebuffer/clipboard.c (die
 * gui.c-Kopie trägt diese Tabelle ein). */
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

#include "netsurf/browser_window.h"
#include "netsurf/clipboard.h"
#include "netsurf/keypress.h"
#include "meldung.h"
#include "aussehen.h"

/* netsurf/src/lib.rs */
void ns_ablage_setzen(const char *text, size_t laenge);
size_t ns_ablage_laenge(void);
size_t ns_ablage_kopieren(char *ziel, size_t max);

static void ablage_holen(char **buffer, size_t *length)
{
	size_t n = ns_ablage_laenge();
	*buffer = NULL;
	*length = 0;
	if (n == 0)
		return;
	*buffer = malloc(n);
	if (*buffer == NULL)
		return;
	*length = ns_ablage_kopieren(*buffer, n);
	if (*length == 0) {
		free(*buffer);
		*buffer = NULL;
	}
}

/* Der Text kommt von der Seite: ohne den Wortabstand, den NetSurf nach einem
 * umbrochenen Stück anhängt, auch wenn nur ein Wort daraus markiert ist */
static bool von_der_seite;

static void ablage_setzen(const char *buffer, size_t length, nsclipboard_styles styles[], int n_styles)
{
	(void)styles;
	(void)n_styles;
	if (buffer == NULL)
		return;
	while (von_der_seite && length > 1 && (buffer[length - 1] == ' ' || buffer[length - 1] == '\n'))
		length--;
	ns_ablage_setzen(buffer, length);
}

struct gui_clipboard_table ns_ablage_tabelle = {
	.get = ablage_holen,
	.set = ablage_setzen,
};

unsigned ns_ablage_zaehler(void); /* netsurf/src/lib.rs */

/* Was auf der Seite markiert ist, gleich in die Zwischenablage (auch wenn das
 * Fenster die Auswahl noch nicht kennt); ohne Auswahl geschieht nichts */
void ns_markiertes_kopieren(struct gui_window *gw, struct browser_window *bw)
{
	unsigned vorher = ns_ablage_zaehler();
	von_der_seite = true;
	browser_window_key_press(bw, NS_KEY_COPY_SELECTION);
	von_der_seite = false;
	if (ns_ablage_zaehler() != vorher)
		ns_meldung_kurz(gw, ns_deutsch() ? "Text kopiert" : "Text copied");
}
