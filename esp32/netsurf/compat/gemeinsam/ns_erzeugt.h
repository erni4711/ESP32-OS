/* ESP32-OS, Browser: Text aus `::before`/`::after`, Leerzeichen (erzeugt.c) */
#ifndef NS_ERZEUGT_H
#define NS_ERZEUGT_H

struct box;
struct dom_node;
struct html_content;

void ns_luecke(struct box *b);
bool ns_symbolschrift(const css_computed_style *s);
void ns_erzeugt(struct dom_node *n, struct html_content *c, struct box *box, struct box *ic, const css_computed_style *stil, bool danach);

/* `<details>`: zugeklappter Inhalt, Tippen, Pfeil */
bool ns_zugeklappt(struct dom_node *n);
bool ns_ladebild(struct html_content *c, struct dom_node *n, const css_computed_style *s, const css_computed_style *eltern, const struct box *um);
void ns_klappen(struct html_content *c, struct dom_node *n);
void ns_klappzeichen(struct dom_node *n, struct html_content *c, struct box *box);
/* `:checked`, Kästchen umgeschaltet */
bool ns_gewaehlt(struct dom_node *n);
void ns_umgestellt(struct html_content *c, struct dom_node *n);
/* formular.c: Ereignisse für Skripte */
bool ns_ereignis_frei(struct dom_string *typ, struct dom_node *ziel, bool sprudelt, bool abbrechbar);
void ns_bedienung_gewechselt(struct dom_node *n);
/* js_quickjs.c: Ein Tippen hat das DOM geändert, gleich neu anlegen */
void ns_js_getippt(struct html_content *c);

/* Text für ein Bild, das (noch) fehlt, wenn es ein eigener Kasten ist */
void ns_ersatztext(struct html_content *c, struct box *box);

#endif
