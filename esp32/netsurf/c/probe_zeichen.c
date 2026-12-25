/* ESP32-OS, Z74/Z81: Gegentest (nur PC) – die gepackte Tabelle der HTML-
 * Zeichennamen (build.rs, hubbub_zeichen_kopie) gegen das Original. */
#include <string.h>
#define hubbub_entities_search_step alt_search_step
#include "tokeniser/entities.c"
#undef hubbub_entities_search_step

hubbub_error hubbub_entities_search_step(uint8_t c, uint32_t *result, int32_t *context);

static int falsch, geprueft;

/* `n` Zeichen Schritt für Schritt in beiden suchen: gleiche Antwort,
 * gleiches Ergebnis, zugleich am Ende */
static void vergleichen(const uint8_t *s, int n)
{
	int32_t a = -1, b = -1;
	int i;
	geprueft++;
	for (i = 0; i < n; i++) {
		uint32_t ra = 1, rb = 2;
		hubbub_error ea = alt_search_step(s[i], &ra, &a);
		hubbub_error eb = hubbub_entities_search_step(s[i], &rb, &b);
		if (ea != eb || (ea == HUBBUB_OK && ra != rb) || (ea == HUBBUB_INVALID && b != -1)) {
			falsch++;
			return;
		}
		if (ea == HUBBUB_INVALID)
			return;
	}
}

static void ablaufen(int32_t p, uint8_t *s, int n)
{
	int b;
	while (p != -1) {
		if (dict[p].lt != -1)
			ablaufen(dict[p].lt, s, n);
		s[n] = dict[p].split;
		vergleichen(s, n + 1);
		/* an jeder Stelle auch ein falsches Zeichen */
		for (b = 1; b < 256; b += 50) {
			s[n] = (uint8_t)(dict[p].split + b);
			vergleichen(s, n + 1);
		}
		if (dict[p].split != 0 && dict[p].eq != -1 && n < 60) {
			s[n] = dict[p].split;
			ablaufen(dict[p].eq, s, n + 1);
		}
		p = dict[p].gt;
	}
}

/* Zahl der Abweichungen; `anzahl` = geprüfte Folgen */
int ns_probe_zeichennamen(int *anzahl)
{
	uint8_t s[64];
	falsch = geprueft = 0;
	ablaufen(0, s, 0);
	*anzahl = geprueft;
	return falsch;
}
