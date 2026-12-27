/* ESP32-OS: gzip-Antworten beim Empfang entpacken.
 *
 * Ein Artikel der Wikipedia ist gepackt 90 statt 520 KB: Ohne das kamen alle
 * Seiten in voller Länge über das WLAN. Benutzt inflate aus zlib, das wegen
 * PNG ohnehin dabei ist.
 */
#include <string.h>

#include <zlib.h>

#include "entpacken.h"

#define STUECK 16384

struct ns_entpacker {
	z_stream z;
	void *(*holen)(size_t);
	void (*geben)(void *);
	bool ganz;
	uint8_t aus[STUECK];
};

static voidpf z_holen(voidpf wer, uInt anzahl, uInt groesse)
{
	return ((struct ns_entpacker *)wer)->holen((size_t)anzahl * groesse);
}

static void z_geben(voidpf wer, voidpf p)
{
	((struct ns_entpacker *)wer)->geben(p);
}

struct ns_entpacker *ns_entpacker_neu(void *(*holen)(size_t), void (*geben)(void *))
{
	struct ns_entpacker *e = holen(sizeof *e);
	if (e == NULL)
		return NULL;
	memset(e, 0, sizeof *e);
	e->holen = holen;
	e->geben = geben;
	e->z.zalloc = z_holen;
	e->z.zfree = z_geben;
	e->z.opaque = e;
	/* (32: gzip oder zlib, erkennt inflate am Kopf) */
	if (inflateInit2(&e->z, MAX_WBITS + 32) != Z_OK) {
		geben(e);
		return NULL;
	}
	return e;
}

bool ns_entpacken(struct ns_entpacker *e, const uint8_t *daten, size_t n, bool (*aus)(void *, const uint8_t *, size_t),
		  void *wer)
{
	e->z.next_in = (z_const Bytef *)daten;
	e->z.avail_in = (uInt)n;
	while (!e->ganz) {
		int r;
		size_t da;
		e->z.next_out = e->aus;
		e->z.avail_out = STUECK;
		r = inflate(&e->z, Z_NO_FLUSH);
		da = STUECK - e->z.avail_out;
		if (da > 0 && !aus(wer, e->aus, da))
			return false;
		if (r == Z_STREAM_END)
			e->ganz = true; /* (was noch folgt, gehört nicht dazu) */
		else if (r == Z_BUF_ERROR)
			break; /* alles gelesen */
		else if (r != Z_OK)
			return false;
	}
	return true;
}

bool ns_entpacker_ganz(const struct ns_entpacker *e)
{
	return e->ganz;
}

void ns_entpacker_weg(struct ns_entpacker *e)
{
	if (e == NULL)
		return;
	inflateEnd(&e->z);
	e->geben(e);
}
