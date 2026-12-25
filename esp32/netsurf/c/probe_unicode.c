/* ESP32-OS, Z74: Gegentest (nur PC) – die Unicode-Antworten aus QuickJS
 * (c/qjs/quickjs-amalgam.c) gegen utf8proc, das NetSurf bisher benutzte. */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "utf8proc.h"

typedef void *ns_neu_fn(void *egal, void *alt, size_t n);
int ns_unicode_klasse(uint32_t c);
int ns_unicode_kombinierend(uint32_t c, ns_neu_fn *neu);
int ns_unicode_nfc(const uint32_t *src, int n, uint32_t *ziel, int platz, ns_neu_fn *neu);

static void *neu(void *egal, void *alt, size_t n)
{
	(void)egal;
	if (n == 0) {
		free(alt);
		return NULL;
	}
	return realloc(alt, n);
}

static int kat_m(int32_t c)
{
	int k = utf8proc_get_property(c)->category;
	return k == UTF8PROC_CATEGORY_MN || k == UTF8PROC_CATEGORY_MC || k == UTF8PROC_CATEGORY_ME;
}

static int zugeteilt(int32_t c)
{
	return utf8proc_get_property(c)->category != UTF8PROC_CATEGORY_CN;
}

/* NFC mit utf8proc, so wie es utils/idna.c tat */
static long nfc_alt(const uint32_t *s, int n, int32_t *ziel, long platz)
{
	uint8_t u[4 * 64 + 1];
	long l = 0, k;
	int i;
	for (i = 0; i < n; i++)
		l += utf8proc_encode_char((int32_t)s[i], u + l);
	k = utf8proc_decompose(u, l, ziel, platz, UTF8PROC_STABLE | UTF8PROC_COMPOSE);
	if (k < 0 || k > platz)
		return -1;
	return utf8proc_normalize_utf32(ziel, k, UTF8PROC_STABLE | UTF8PROC_COMPOSE);
}

static int gleich(const uint32_t *s, int n)
{
	int32_t a[512];
	uint32_t b[512];
	long ka = nfc_alt(s, n, a, 512);
	int kb = ns_unicode_nfc(s, n, b, 512, neu);
	return ka == kb && ka > 0 && memcmp(a, b, (size_t)ka * 4) == 0;
}

/* Jedes in utf8proc zugeteilte Zeichen: `was` 0 = Virama, 1 = Kategorie M
 * (nur jedes 7. und alle M, weil die Kategorie jedes Mal neu berechnet
 * wird), 2 = NFC des einzelnen Zeichens. Liefert die Zahl der Abweichungen,
 * in `erste` die erste; `geprueft` zählt mit. */
int ns_probe_unicode_alle(int was, uint32_t *erste, uint32_t *geprueft)
{
	int32_t c;
	int falsch = 0;
	*erste = *geprueft = 0;
	for (c = 0; c < 0x110000; c++) {
		int ok;
		uint32_t s = (uint32_t)c;
		if ((c >= 0xD800 && c < 0xE000) || !zugeteilt(c))
			continue;
		if (was == 1 && !kat_m(c) && c % 7 != 0)
			continue;
		if (was == 0)
			ok = (utf8proc_get_property(c)->combining_class == 9) == (ns_unicode_klasse(s) == 9);
		else if (was == 1)
			ok = kat_m(c) == ns_unicode_kombinierend(s, neu);
		else
			ok = gleich(&s, 1);
		(*geprueft)++;
		if (!ok && falsch++ == 0)
			*erste = s;
	}
	return falsch;
}

/* `runden` Zufallsfolgen aus Buchstaben, Kombinationszeichen und Hangul */
int ns_probe_unicode_folgen(uint32_t runden)
{
	static const uint32_t bereiche[][2] = {
		{'a', 'z'}, {0xC0, 0x17F}, {0x300, 0x36F}, {0x300, 0x36F}, {0x370, 0x3FF}, {0x591, 0x5C7},
		{0x5D0, 0x5EA}, {0x64B, 0x65F}, {0x900, 0x97F}, {0x9BE, 0x9D7}, {0xB3E, 0xB57}, {0xDCA, 0xDDF},
		{0x1100, 0x1112}, {0x1161, 0x1175}, {0x11A8, 0x11C2}, {0xAC00, 0xD7A3}, {0x1E00, 0x1FFF}, {0x3041, 0x309A},
	};
	uint32_t r = 2463534242u, i, falsch = 0;
	for (i = 0; i < runden; i++) {
		uint32_t s[12];
		int n, k;
		r ^= r << 13; r ^= r >> 17; r ^= r << 5;
		n = 1 + (int)(r % 12);
		for (k = 0; k < n; k++) {
			const uint32_t *b;
			do {
				r ^= r << 13; r ^= r >> 17; r ^= r << 5;
				b = bereiche[r % (sizeof bereiche / sizeof bereiche[0])];
				s[k] = b[0] + (r >> 8) % (b[1] - b[0] + 1);
			} while (!zugeteilt((int32_t)s[k]));
		}
		if (!gleich(s, n))
			falsch++;
	}
	return (int)falsch;
}
