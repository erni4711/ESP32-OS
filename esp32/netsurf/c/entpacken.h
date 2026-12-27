/* ESP32-OS: gzip-Antworten beim Empfang entpacken (c/entpacken.c) */
#ifndef NS_ENTPACKEN_H
#define NS_ENTPACKEN_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

struct ns_entpacker;

/* Speicher kommt vom Aufrufer: Am Board gehören laufende Abrufe dem System,
 * nicht dem Programm. NULL: kein Speicher. */
struct ns_entpacker *ns_entpacker_neu(void *(*holen)(size_t), void (*geben)(void *));

/* Entpackt ein Stück und gibt den Klartext in Stücken an `aus` (false: nicht
 * weiter). false: Daten kaputt oder `aus` wollte nicht weiter. */
bool ns_entpacken(struct ns_entpacker *e, const uint8_t *daten, size_t n, bool (*aus)(void *, const uint8_t *, size_t),
		  void *wer);

/* Kam das Ende der gepackten Daten an? */
bool ns_entpacker_ganz(const struct ns_entpacker *e);
void ns_entpacker_weg(struct ns_entpacker *e);

#endif
