/* ESP32-OS, B2: Transport am Board (c/transport.h) über esp_http_client.
 *
 * - HTTPS mit Zertifikatsprüfung gegen das Zertifikatsbündel von ESP-IDF
 *   (esp_crt_bundle_attach, nie abgeschaltet); ungültige Zertifikate
 *   lassen die Verbindung scheitern → Fehlerseite.
 * - Zwei feste Arbeiter-Tasks (Stapel im PSRAM, einmal angelegt und dann
 *   immer wieder benutzt) und eine Warteschlange der Anfragen; NetSurf holt
 *   die Ereignisse ohne zu warten ab. Ein Task je Anfrage kostete bei
 *   Seiten mit vielen Bildern (Wikipedia: ~40 Abrufe) zu viel internen RAM
 *   (FreeRTOS-/lwIP-Objekte je Task, Puffer von esp_http_client) – danach
 *   scheiterten DNS und neue Verbindungen. Die Puffer von esp_http_client
 *   bleiben klein (sie liegen meist im knappen internen RAM).
 * - Weiterleitungen folgt NetSurf selbst (disable_auto_redirect).
 * - Speicher aus dem Systemheap (heap_caps), nicht aus dem Heap des
 *   Programms: wird der Browser beendet, läuft eine Anfrage sauber zu Ende
 *   und gibt sich selbst frei (Zählung der Halter).
 * Liegt ausserhalb des Neustart-Abschnitts (netsurf.lf): seine statischen
 * Daten gehören dem System, nicht dem einzelnen Browserlauf.
 */
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>

#include "esp_crt_bundle.h"
#include "esp_heap_caps.h"
#include "esp_http_client.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "esp_netif.h"
#include "lwip/dns.h"
#include "lwip/netdb.h"
#include "lwip/sockets.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"

#include "entpacken.h"
#include "transport.h"

/* Sprache der Fehlertexte wie die Meldungsleiste (c/meldung.c): Deutsch
 * bei LANGUAGE=de…, sonst Englisch */
extern _Bool ns_deutsch(void);
#define SPRACHE(de, en) (ns_deutsch() ? (de) : (en))

#define PARALLEL 2
/* Antwortet ein Rechner so lange nicht, zählt sein Arbeiter nicht mehr mit:
 * Zwei tote Adressen hielten sonst alles andere bis zu 20 s auf, auch die
 * nächste Seite nach „Stopp“. Dafür springen höchstens zwei weitere ein. */
#define HAENGT_US (3 * 1000 * 1000)
#define ERSATZ 2
/* … und nur, wenn für eine weitere Verbindung (rund 16 KB) über die Reserve
 * unten hinaus Platz ist: Sonst nähme der Neue einen Abruf und liesse ihn
 * scheitern, statt ihn dem nächsten freien Arbeiter zu lassen. */
#define ERSATZ_INTERN (48 * 1024)
/* Über den Programmen (3), aber unter der Anzeige- und Eingabeschleife (5,
 * auf beiden Kernen): Ein TLS-Handschlag rechnet einige hundert Millisekunden
 * am Stück; gleich hoch wie sie nahmen ihr zwei davon die halbe Rechenzeit */
#define ABRUF_PRIO 4
#define STAPEL (12 * 1024)
/* BR1: neue Verbindung nur mit dieser Reserve an internem RAM (WLAN,
 * esp_hosted und lwIP brauchen ihn; bei 0 KB bricht die Firmware ab).
 * Sonst bis WARTE_INTERN_US warten, dann Fehler „zu wenig Speicher“. */
#define RESERVE_INTERN (32 * 1024)
#define WARTE_INTERN_US (15 * 1000 * 1000)
#define BLOCK 8192
/* Puffer von esp_http_client: eine Kopfzeile der Antwort muss in PUFFER_RX
 * passen (Wikipedia schickt lange Content-Security-Policy-Zeilen; 2 KB gab
 * „Out of buffer“). Ab 1 KB legt malloc sie in den PSRAM
 * (CONFIG_SPIRAM_MALLOC_ALWAYSINTERNAL). */
#define PUFFER_RX 8192
/* Z24: 16 KB statt 4 KB – Anfragezeile und Kopfzeilen (Cookies bis 8000
 * Zeichen, c/abruf.c COOKIE_MAX) müssen ganz hinein; mit 4 KB brach IDF das
 * Senden der Kopfzeilen ohne Leerzeile ab und meldete OK. Liegt wie
 * PUFFER_RX im PSRAM. */
#define PUFFER_TX 16384
/* Fehlerbericht 24.11.: Empfangene Daten warten als 4-KB-Blöcke im PSRAM
 * (System-Heap), bis NetSurf sie abholt – ohne Grenze füllte ein grosser
 * Abruf den PSRAM, dann scheiterten Belegungen anderer Programme (Startmenü)
 * und die Firmware brach ab. Der Arbeiter liest nur weiter, solange
 * höchstens WARTEND_MAX Bytes warten und höchstens die Hälfte dessen, was
 * über PSRAM_RESERVE hinaus frei ist (`warten_erlaubt`). Der meiste PSRAM
 * gehört fest den Programmen, daneben sind rund 640 KB frei: Mit einer
 * Reserve von 1,5 MB wartete jeder Block, bis NetSurf den vorigen geholt
 * hatte, und eine Seite kam mit 70 KB/s. */
#define WARTEND_MAX (256 * 1024)
/* Z24: Mindestrate beim Lesen – ein Server, der in MIN_FENSTER_US
 * Lesezeit (Wartezeit in esp_http_client_read, nicht das Warten auf
 * NetSurf) weniger als MIN_BYTES schickt, hielt einen der zwei Arbeiter
 * sonst unbegrenzt (die 20 s gelten je Lesen). Grosse Downloads mit
 * gewöhnlicher Rate laufen weiter. */
#define MIN_FENSTER_US (60 * 1000 * 1000)
#define MIN_BYTES 4096
/* Z24: Ein Rechner, zu dem gerade keine Verbindung zustande kam, gilt so
 * lange als nicht erreichbar (seine übrigen Bilder und Skripte scheitern
 * sofort statt je bis 20 s); ein Neuladen danach versucht es neu */
#define TOT_US (10 * 1000 * 1000)
#define PSRAM_RESERVE (256 * 1024)
/* Fertige Verbindungen bleiben für die nächste Datei vom selben Rechner
 * offen: Eine neue kostet mit TLS 1,3 s, auch für ein Symbol von 414 Byte.
 * Jede hält rund 50 KB PSRAM. Die Server schliessen meist nach 15 bis 75 s. */
#define RUHEND_MAX 3
#define RUHEND_US (20 * 1000 * 1000)

static const char *TAG = "ns_abruf";

struct knoten {
	struct knoten *next;
	struct ns_transport_ereignis e;
	void *speicher; /* text bzw. daten */
};

struct ns_transport {
	struct knoten *erster, *letzter; /* Warteschlange */
	struct knoten *kopf_erster, *kopf_letzter; /* Kopfzeilen bis zum Status */
	struct knoten *zuletzt; /* zuletzt abgeholt (gültig bis zum nächsten) */
	struct knoten *schluss; /* fürs Ende, auch wenn sonst kein Platz mehr ist */
	size_t wartend; /* unter `sperre`: Bytes in NS_T_DATEN, noch nicht abgeholt */
	int halter; /* unter `sperre`: Besitzer (NetSurf) und Arbeiter */
	volatile bool abgebrochen;
	struct ns_transport *weiter; /* Warteschlange der Arbeiter */
	char *url, *methode, *kopfzeilen, *agent;
	void *koerper;
	size_t koerper_n;
	/* BR1: Browser-Sitzung des Auftraggebers; der Besitzer hat freigegeben
	 * (unter `sperre`) */
	unsigned sitzung;
	bool besitzer_weg;
	/* Z24: Antwort mit „Transfer-Encoding: chunked“ (dann zählt nur ein
	 * vollständig empfangener letzter Chunk als Ende) */
	bool chunked;
	bool gepackt; /* „Content-Encoding: gzip“ */
	/* (unter `sperre`) */
	enum { WARTET, LAEUFT, HAENGT } stand;
	int64_t seit; /* beim Arbeiter; 0, sobald die Antwort begonnen hat */
	/* Liste aller lebenden Abrufe (unter `sperre`), für den Sitzungswechsel */
	struct ns_transport *alle_vor, *alle_nach;
};

/* Eine Sperre für alle Abrufe: kurzer kritischer Abschnitt (Spinlock) statt
 * Mutex. Der Browser-Faden kann zwangsbeendet (angehalten) werden; hielte
 * er dabei einen Mutex, blieben die Arbeiter für immer stehen. In einem
 * kritischen Abschnitt kann eine Aufgabe nicht angehalten werden. In der
 * Sperre nur Zeiger und Zähler – kein malloc/free, kein Warten. */
static portMUX_TYPE sperre = portMUX_INITIALIZER_UNLOCKED;
static struct ns_transport *alle;
/* (unter `sperre`) Arbeiter, deren Abruf vorangeht, und die übrigen, die noch
 * auf einen toten Rechner oder für niemanden mehr warten */
static int laufend, haengend;

static void haengt_gesperrt(struct ns_transport *t)
{
	if (t->stand == LAEUFT) {
		t->stand = HAENGT;
		laufend--;
		haengend++;
	}
}

/* BR1: Nummer der laufenden Browser-Sitzung (Systemdaten, überlebt das
 * Programmende). Ein Abruf aus einer früheren Sitzung gehört einem Browser,
 * den es nicht mehr gibt (z. B. zwangsbeendet): nicht mehr laden – sonst
 * belegen seine Verbindungen weiter internen RAM und halten die Arbeiter
 * für die neue Seite auf. */
static volatile unsigned sitzung;

static void zerstoeren(struct ns_transport *t);

/* Halter abgeben (unter `sperre`); true = der letzte, dann ist `t` schon
 * aus der Liste genommen und muss ausserhalb der Sperre zerstört werden */
static bool abgeben_gesperrt(struct ns_transport *t)
{
	if (--t->halter > 0)
		return false;
	if (t->alle_vor)
		t->alle_vor->alle_nach = t->alle_nach;
	else if (alle == t)
		alle = t->alle_nach;
	if (t->alle_nach)
		t->alle_nach->alle_vor = t->alle_vor;
	t->alle_vor = t->alle_nach = NULL;
	return true;
}

void ns_transport_neue_sitzung(void)
{
	/* Abrufe früherer Sitzungen: deren Besitzer (ein beendeter Browser)
	 * gibt nie mehr frei – für ihn abgeben. Laufende beendet der Arbeiter
	 * danach selbst (verwaist), fertige werden gleich zerstört. */
	struct ns_transport *weg = NULL, *t, *n;
	taskENTER_CRITICAL(&sperre);
	sitzung++;
	for (t = alle; t != NULL; t = n) {
		n = t->alle_nach;
		if (t->sitzung != sitzung && !t->besitzer_weg) {
			t->besitzer_weg = true;
			t->abgebrochen = true;
			haengt_gesperrt(t);
			if (abgeben_gesperrt(t)) {
				t->alle_nach = weg;
				weg = t;
			}
		}
	}
	taskEXIT_CRITICAL(&sperre);
	while (weg != NULL) {
		n = weg->alle_nach;
		zerstoeren(weg);
		weg = n;
	}
}

static bool verwaist(const struct ns_transport *t)
{
	return t->sitzung != sitzung;
}

/* Warteschlange der noch nicht begonnenen Anfragen (unter `sperre`) */
static SemaphoreHandle_t arbeit;
static StaticSemaphore_t arbeit_speicher;
static struct ns_transport *schlange_erster, *schlange_letzter;
static int arbeiter_anzahl;

static void *neu(size_t n)
{
	return heap_caps_calloc(1, n ? n : 1, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT);
}

static char *kopie(const char *s)
{
	size_t l;
	char *d;
	if (s == NULL)
		return NULL;
	l = strlen(s);
	d = neu(l + 1);
	if (d != NULL)
		memcpy(d, s, l + 1);
	return d;
}

static void knoten_frei(struct knoten *k)
{
	if (k != NULL) {
		heap_caps_free(k->speicher);
		heap_caps_free(k);
	}
}

/* Ereignis anlegen (Text bzw. Daten werden kopiert); NULL: kein Platz, auch
 * nicht nur für den Inhalt */
static struct knoten *knoten_neu(enum ns_transport_art art, long status, const char *text, const void *daten, size_t n)
{
	struct knoten *k = neu(sizeof *k);
	if (k == NULL)
		return NULL;
	k->e.art = art;
	k->e.status = status;
	if (text != NULL) {
		k->speicher = kopie(text);
		k->e.text = k->speicher;
	} else if (daten != NULL && n > 0) {
		k->speicher = neu(n);
		if (k->speicher != NULL)
			memcpy(k->speicher, daten, n);
		k->e.daten = k->speicher;
		k->e.n = n;
	} else {
		return k;
	}
	if (k->speicher == NULL) {
		heap_caps_free(k);
		return NULL;
	}
	return k;
}

static void einreihen(struct ns_transport *t, struct knoten *k)
{
	if (k == NULL)
		return;
	taskENTER_CRITICAL(&sperre);
	if (t->letzter)
		t->letzter->next = k;
	else
		t->erster = k;
	t->letzter = k;
	if (k->e.art == NS_T_DATEN)
		t->wartend += k->e.n;
	taskEXIT_CRITICAL(&sperre);
}

/* false: kein Platz. Das Ende kommt trotzdem an, sonst lüde die Seite ewig. */
static bool melden(struct ns_transport *t, enum ns_transport_art art, long status, const char *text, const void *daten,
		   size_t n)
{
	struct knoten *k = knoten_neu(art, status, text, daten, n);
	if (k == NULL && (art == NS_T_FERTIG || art == NS_T_FEHLER)) {
		k = t->schluss;
		t->schluss = NULL;
		if (k != NULL)
			k->e.art = art;
	}
	einreihen(t, k);
	return k != NULL;
}

/* Kopfzeilen einer Antwort, die nicht ganz kam, vergessen */
static void kopf_vergessen(struct ns_transport *t)
{
	while (t->kopf_erster) {
		struct knoten *k = t->kopf_erster;
		t->kopf_erster = k->next;
		knoten_frei(k);
	}
	t->kopf_letzter = NULL;
	t->chunked = t->gepackt = false;
}

/* Abruf zerstören (keine Halter mehr, nicht in der Liste) */
static void zerstoeren(struct ns_transport *t)
{
	while (t->erster) {
		struct knoten *k = t->erster;
		t->erster = k->next;
		knoten_frei(k);
	}
	kopf_vergessen(t);
	knoten_frei(t->zuletzt);
	knoten_frei(t->schluss);
	heap_caps_free(t->url);
	heap_caps_free(t->methode);
	heap_caps_free(t->kopfzeilen);
	heap_caps_free(t->agent);
	heap_caps_free(t->koerper);
	heap_caps_free(t);
}

/* Arbeiter gibt ab */
static void loslassen(struct ns_transport *t)
{
	bool weg;
	taskENTER_CRITICAL(&sperre);
	if (t->stand == LAEUFT)
		laufend--;
	else
		haengend--;
	t->stand = WARTET;
	weg = abgeben_gesperrt(t);
	taskEXIT_CRITICAL(&sperre);
	if (weg)
		zerstoeren(t);
}

/* Kopfzeilen der Antwort sammeln (kommen vor dem Status) */
static esp_err_t ereignis(esp_http_client_event_t *ev)
{
	struct ns_transport *t = ev->user_data;
	if (ev->event_id == HTTP_EVENT_ON_HEADER) {
		taskENTER_CRITICAL(&sperre); /* (64 Bit: der andere Kern läse sonst halb) */
		t->seit = 0;
		taskEXIT_CRITICAL(&sperre);
	}
	if (ev->event_id == HTTP_EVENT_ON_HEADER && ev->header_key && ev->header_value) {
		size_t l = strlen(ev->header_key) + strlen(ev->header_value) + 3;
		char *z = neu(l);
		struct knoten *k;
		if (z == NULL)
			return ESP_OK;
		snprintf(z, l, "%s: %s", ev->header_key, ev->header_value);
		if (strcasecmp(ev->header_key, "Transfer-Encoding") == 0 && strcasestr(ev->header_value, "chunked") != NULL)
			t->chunked = true;
		if (strcasecmp(ev->header_key, "Content-Encoding") == 0 && strcasestr(ev->header_value, "gzip") != NULL)
			t->gepackt = true;
		k = knoten_neu(NS_T_KOPF, 0, z, NULL, 0);
		heap_caps_free(z);
		if (k == NULL)
			return ESP_OK;
		if (t->kopf_letzter)
			t->kopf_letzter->next = k;
		else
			t->kopf_erster = k;
		t->kopf_letzter = k;
	}
	return ESP_OK;
}

/* Die Kopfzeilen der Antwort weitergeben. Entpackt wird hier: Verpackung und
 * Länge der gepackten Daten gehen NetSurf nichts an. */
static void kopf_einreihen(struct ns_transport *t)
{
	struct knoten *k = t->kopf_erster, *n;
	t->kopf_erster = t->kopf_letzter = NULL;
	for (; k != NULL; k = n) {
		n = k->next;
		k->next = NULL;
		if (t->gepackt && k->e.text != NULL &&
		    (strncasecmp(k->e.text, "Content-Encoding:", 17) == 0 || strncasecmp(k->e.text, "Content-Length:", 15) == 0))
			knoten_frei(k);
		else
			einreihen(t, k);
	}
}

/* „Name: Wert\r\n…“ → esp_http_client_set_header, oder (`weg`) die Zeilen
 * der vorigen Anfrage entfernen */
static void kopfzeilen_setzen(esp_http_client_handle_t cl, const char *alle, bool weg)
{
	const char *z = alle;
	while (z && *z) {
		const char *ende = strstr(z, "\r\n");
		size_t l = ende ? (size_t)(ende - z) : strlen(z);
		char *zeile = neu(l + 1), *dp;
		if (zeile == NULL)
			return;
		memcpy(zeile, z, l);
		dp = strchr(zeile, ':');
		if (dp != NULL) {
			char *wert = dp + 1;
			*dp = '\0';
			while (*wert == ' ')
				wert++;
			if (weg)
				esp_http_client_delete_header(cl, zeile);
			else
				esp_http_client_set_header(cl, zeile, wert);
		}
		heap_caps_free(zeile);
		z = ende ? ende + 2 : NULL;
	}
}

static size_t warten_erlaubt(void)
{
	size_t frei = heap_caps_get_largest_free_block(MALLOC_CAP_SPIRAM);
	size_t w = frei > PSRAM_RESERVE ? (frei - PSRAM_RESERVE) / 2 : 0;
	return w < WARTEND_MAX ? w : WARTEND_MAX;
}

/* Warten, bis NetSurf genug abgeholt hat und der PSRAM Luft hat (siehe
 * WARTEND_MAX). false: abgebrochen bzw. verwaist. */
static bool platz_abwarten(struct ns_transport *t)
{
	for (;;) {
		size_t w;
		if (t->abgebrochen || verwaist(t))
			return false;
		taskENTER_CRITICAL(&sperre);
		w = t->wartend;
		taskEXIT_CRITICAL(&sperre);
		if (w <= warten_erlaubt())
			return true;
		/* nichts wartet mehr, und doch zu wenig PSRAM: weiterlesen, sonst
		 * stünde der Abruf für immer (andere geben frei oder NetSurf meldet
		 * selbst Speichermangel) */
		if (w == 0)
			return true;
		vTaskDelay(pdMS_TO_TICKS(5));
	}
}

/* Entpackte Daten weitergeben (c/entpacken.c). Fehlt der Platz, eine Weile
 * warten; ein Stück auszulassen gäbe eine Seite mit Loch, die als ganz gilt. */
static bool klartext(void *wer, const uint8_t *daten, size_t n)
{
	struct ns_transport *t = wer;
	int i;
	for (i = 0; i < 300; i++) {
		if (!platz_abwarten(t))
			return false;
		if (melden(t, NS_T_DATEN, 0, NULL, daten, n))
			return true;
		vTaskDelay(pdMS_TO_TICKS(10));
	}
	ESP_LOGW(TAG, "kein Platz für %u Byte: %.100s", (unsigned)n, t->url);
	return false;
}

/* Eine Verbindung samt dem, was für die nächste Anfrage zu wissen ist */
struct verbindung {
	esp_http_client_handle_t cl;
	char *ursprung;	  /* „https://rechner:port“ */
	char *kopfzeilen; /* der letzten Anfrage */
	int64_t frei_seit;
};
static struct verbindung ruhend[RUHEND_MAX]; /* unter `sperre`; cl NULL = leer */

static void verbindung_zu(struct verbindung *v)
{
	if (v->cl != NULL)
		esp_http_client_cleanup(v->cl);
	heap_caps_free(v->ursprung);
	heap_caps_free(v->kopfzeilen);
	memset(v, 0, sizeof *v);
}

/* Schliesst ruhende Verbindungen, die älter als `alter` sind. Liefert, ob
 * noch welche da sind. */
static bool ruhende_altern(int64_t alter)
{
	bool rest = false;
	int i;
	for (i = 0; i < RUHEND_MAX; i++) {
		struct verbindung v = {0};
		int64_t jetzt = esp_timer_get_time();
		taskENTER_CRITICAL(&sperre);
		if (ruhend[i].cl != NULL) {
			if (jetzt - ruhend[i].frei_seit >= alter) {
				v = ruhend[i];
				memset(&ruhend[i], 0, sizeof ruhend[i]);
			} else {
				rest = true;
			}
		}
		taskEXIT_CRITICAL(&sperre);
		verbindung_zu(&v);
	}
	return rest;
}

/* Hat der Server geschlossen? Ohne Anfrage gibt es nichts zu lesen: Ist doch
 * etwas da, ist es das Ende. */
static bool noch_offen(esp_http_client_handle_t cl)
{
	int s = esp_http_client_get_socket(cl);
	struct timeval z = {0, 0};
	fd_set r;
	if (s < 0)
		return false;
	FD_ZERO(&r);
	FD_SET(s, &r);
	return lwip_select(s + 1, &r, NULL, NULL, &z) == 0;
}

/* Eine ruhende Verbindung zu diesem Rechner nehmen */
static bool ruhende_nehmen(const char *ursprung, struct verbindung *v)
{
	for (;;) {
		int i;
		memset(v, 0, sizeof *v);
		taskENTER_CRITICAL(&sperre);
		for (i = 0; i < RUHEND_MAX && v->cl == NULL; i++) {
			if (ruhend[i].cl != NULL && strcmp(ruhend[i].ursprung, ursprung) == 0) {
				*v = ruhend[i];
				memset(&ruhend[i], 0, sizeof ruhend[i]);
			}
		}
		taskEXIT_CRITICAL(&sperre);
		if (v->cl == NULL)
			return false;
		if (esp_timer_get_time() - v->frei_seit < RUHEND_US && noch_offen(v->cl))
			return true;
		verbindung_zu(v);
	}
}

/* Die Verbindung für später aufheben; ist kein Platz, geht die älteste */
static void ruhende_legen(struct verbindung *v)
{
	struct verbindung alt = {0};
	int i, ziel = 0;
	esp_http_client_set_user_data(v->cl, NULL);
	v->frei_seit = esp_timer_get_time();
	taskENTER_CRITICAL(&sperre);
	for (i = 0; i < RUHEND_MAX; i++) {
		if (ruhend[i].cl == NULL) {
			ziel = i;
			break;
		}
		if (ruhend[i].frei_seit < ruhend[ziel].frei_seit)
			ziel = i;
	}
	alt = ruhend[ziel];
	ruhend[ziel] = *v;
	taskEXIT_CRITICAL(&sperre);
	memset(v, 0, sizeof *v);
	verbindung_zu(&alt);
}

/* Rechner und Port aus der URL (http[s]://rechner[:port]/…) */
static bool url_rechner(const char *url, char *rechner, size_t n, int *port)
{
	const char *p = strstr(url, "://");
	size_t l = 0;
	*port = strncmp(url, "https", 5) == 0 ? 443 : 80;
	if (p == NULL)
		return false;
	p += 3;
	/* Benutzerangaben (user:pass@) überspringen */
	{
		const char *at = strchr(p, '@');
		const char *sl = strchr(p, '/');
		if (at != NULL && (sl == NULL || at < sl))
			p = at + 1;
	}
	if (*p == '[')
		return false; /* IPv6-Literal: keine eigene Diagnose */
	while (p[l] != '\0' && p[l] != '/' && p[l] != ':' && p[l] != '?' && p[l] != '#')
		l++;
	if (l == 0 || l >= n)
		return false;
	memcpy(rechner, p, l);
	rechner[l] = '\0';
	if (p[l] == ':')
		*port = atoi(p + l + 1);
	return *port > 0;
}

/* Fehlerbericht 24.11.: Statt „ESP_ERR_HTTP_CONNECT“ sagen, woran es liegt.
 * Nach einer gescheiterten Verbindung der Reihe nach prüfen: Namensauflösung
 * (DNS), TCP-Verbindung zum Server (5 s), sonst liegt es an TLS. */
/* Letzte Erklärung je Rechner (30 s): fehlgeschlagene Bilder und Skripte
 * desselben Rechners prüfen nicht jedes Mal erneut (blockiert sonst die
 * zwei Arbeiter, Review 24.11.) */
static struct {
	char rechner[128];
	char meldung[384];
	int64_t zeit;
	/* Z24-Review: DNS bzw. TCP scheiterte (nicht TLS o. ä.) */
	bool unerreichbar;
	int port;
} zuletzt_erklaert;

/* `tls`: Die Verbindung stand, erst die Verschlüsselung scheiterte. true: Der
 * Server ist jetzt erreichbar und am Zertifikat lag es nicht, ein neuer Versuch
 * lohnt sich (nur mit `nochmal`; dann steht nichts in `m`) */
static bool verbindung_erklaeren(struct ns_transport *t, bool tls, bool nochmal, char *m, size_t n)
{
	const char *url = t->url;
	char rechner[128];
	char a1[16], a2[16], ziel_text[16];
	int port;
	struct addrinfo hinweis, *ai = NULL;
	struct sockaddr_in ziel;
	esp_netif_ip_info_t ip;
	esp_netif_t *netz = esp_netif_get_handle_from_ifkey("WIFI_STA_DEF");
	char wlan[96] = "";
	int s, fehler = 0;
	if (netz != NULL && esp_netif_get_ip_info(netz, &ip) == ESP_OK) {
		const ip_addr_t *dns = dns_getserver(0);
		char d[48] = "-";
		if (dns != NULL)
			ipaddr_ntoa_r(dns, d, sizeof d);
		snprintf(wlan, sizeof wlan, SPRACHE(" (eigene IP %s, Router %s, DNS %s)", " (own IP %s, router %s, DNS %s)"), esp_ip4addr_ntoa(&ip.ip, a1, sizeof a1),
			 esp_ip4addr_ntoa(&ip.gw, a2, sizeof a2), d);
	}
	if (!url_rechner(url, rechner, sizeof rechner, &port)) {
		snprintf(m, n, SPRACHE("Verbindung gescheitert%s", "Connection failed%s"), wlan);
		return false;
	}
	taskENTER_CRITICAL(&sperre);
	if (zuletzt_erklaert.zeit != 0 && esp_timer_get_time() - zuletzt_erklaert.zeit < 30 * 1000 * 1000 &&
	    strcmp(zuletzt_erklaert.rechner, rechner) == 0) {
		snprintf(m, n, "%s", zuletzt_erklaert.meldung);
		taskEXIT_CRITICAL(&sperre);
		return false;
	}
	taskEXIT_CRITICAL(&sperre);
	if (t->abgebrochen || verwaist(t)) {
		snprintf(m, n, "%s", SPRACHE("Abgebrochen", "Cancelled"));
		return false;
	}
	memset(&hinweis, 0, sizeof hinweis);
	hinweis.ai_family = AF_INET;
	hinweis.ai_socktype = SOCK_STREAM;
	if (lwip_getaddrinfo(rechner, NULL, &hinweis, &ai) != 0 || ai == NULL) {
		snprintf(m, n,
			 SPRACHE("Adresse %s nicht gefunden (DNS-Fehler): Der Namensserver antwortet nicht oder kennt den Namen nicht%s. "
				 "Hat dieses WLAN Internet?",
				 "Address %s not found (DNS error): the name server does not answer or does not know the name%s. "
				 "Does this Wi-Fi have internet access?"),
			 rechner, wlan);
		fehler = -1;
		goto merken;
	}
	memcpy(&ziel, ai->ai_addr, sizeof ziel);
	lwip_freeaddrinfo(ai);
	ziel.sin_port = htons((uint16_t)port);
	inet_ntoa_r(ziel.sin_addr, ziel_text, sizeof ziel_text);
	if (t->abgebrochen || verwaist(t)) {
		snprintf(m, n, "%s", SPRACHE("Abgebrochen", "Cancelled"));
		return false;
	}
	s = lwip_socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
	if (s >= 0) {
		struct timeval z = { 5, 0 };
		int fl = lwip_fcntl(s, F_GETFL, 0);
		int rc;
		lwip_fcntl(s, F_SETFL, fl | O_NONBLOCK);
		rc = lwip_connect(s, (struct sockaddr *)&ziel, sizeof ziel);
		if (rc != 0 && errno != EINPROGRESS) {
			fehler = errno != 0 ? errno : EHOSTUNREACH;
		} else if (rc != 0) {
			fd_set w;
			FD_ZERO(&w);
			FD_SET(s, &w);
			if (lwip_select(s + 1, NULL, &w, NULL, &z) == 1) {
				socklen_t l = sizeof fehler;
				lwip_getsockopt(s, SOL_SOCKET, SO_ERROR, &fehler, &l);
			} else {
				fehler = ETIMEDOUT;
			}
		}
		lwip_close(s);
	} else {
		fehler = ENOMEM;
	}
	if (fehler == 0 && nochmal && !tls)
		return true;
	if (fehler == ECONNREFUSED) {
		snprintf(m, n, SPRACHE("Der Server %s (%s) lehnt die Verbindung auf Port %d ab.", "The server %s (%s) refuses the connection on port %d."), rechner, ziel_text, port);
	} else if (fehler != 0) {
		snprintf(m, n,
			 SPRACHE("Keine Verbindung ins Internet: %s (%s) antwortet nicht. Das WLAN ist verbunden%s, lässt aber "
				 "nichts durch – Anmeldeseite des WLANs (Hotel, Zug, Café) oder Router ohne Internet?",
				 "No connection to the internet: %s (%s) does not answer. The Wi-Fi is connected%s but lets "
				 "nothing through – Wi-Fi login page (hotel, train, café) or router without internet?"),
			 rechner, ziel_text, wlan);
	} else if (tls) {
		snprintf(m, n,
			 SPRACHE("Sichere Verbindung zu %s gescheitert (TLS): Zertifikat ungültig, abgelaufen oder die Uhrzeit "
				 "stimmt nicht.",
				 "Secure connection to %s failed (TLS): certificate invalid or expired, or the clock is wrong."),
			 rechner);
	} else {
		snprintf(m, n, SPRACHE("Der Server %s antwortet nicht wie erwartet.", "The server %s does not answer as expected."), rechner);
	}
merken:
	taskENTER_CRITICAL(&sperre);
	snprintf(zuletzt_erklaert.rechner, sizeof zuletzt_erklaert.rechner, "%s", rechner);
	snprintf(zuletzt_erklaert.meldung, sizeof zuletzt_erklaert.meldung, "%s", m);
	zuletzt_erklaert.zeit = esp_timer_get_time();
	zuletzt_erklaert.unerreichbar = fehler != 0;
	zuletzt_erklaert.port = port;
	taskEXIT_CRITICAL(&sperre);
	return false;
}

/* Hat das WLAN eine Adresse? Beim Trennen setzt esp_netif sie auf 0; die
 * Namensserver bleiben eingetragen, eine Auflösung wartete 14 s und mehr */
bool ns_transport_wlan(void)
{
	esp_netif_ip_info_t ip;
	return esp_netif_get_ip_info(esp_netif_get_handle_from_ifkey("WIFI_STA_DEF"), &ip) == ESP_OK && ip.ip.addr != 0;
}

/* Neue Anfrage auf der Verbindung `v` vorbereiten */
static bool anfrage_vorbereiten(struct verbindung *v, struct ns_transport *t, const char *ursprung)
{
	esp_http_client_method_t methode = strcmp(t->methode, "POST") == 0   ? HTTP_METHOD_POST :
					   strcmp(t->methode, "PUT") == 0    ? HTTP_METHOD_PUT :
					   strcmp(t->methode, "PATCH") == 0  ? HTTP_METHOD_PATCH :
					   strcmp(t->methode, "DELETE") == 0 ? HTTP_METHOD_DELETE :
									       HTTP_METHOD_GET;
	if (v->cl != NULL) {
		esp_http_client_set_user_data(v->cl, t);
		kopfzeilen_setzen(v->cl, v->kopfzeilen, true);
		if (esp_http_client_set_url(v->cl, t->url) != ESP_OK)
			return false;
		esp_http_client_set_method(v->cl, methode);
	} else {
		esp_http_client_config_t c;
		memset(&c, 0, sizeof c);
		c.url = t->url;
		c.crt_bundle_attach = esp_crt_bundle_attach;
		c.disable_auto_redirect = true;
		c.user_agent = t->agent;
		c.buffer_size = PUFFER_RX;
		c.buffer_size_tx = PUFFER_TX;
		c.event_handler = ereignis;
		c.user_data = t;
		c.keep_alive_enable = false;
		c.method = methode;
		v->cl = esp_http_client_init(&c);
		v->ursprung = kopie(ursprung);
		if (v->cl == NULL || v->ursprung == NULL)
			return false;
		esp_http_client_set_header(v->cl, "Accept-Encoding", "gzip");
	}
	heap_caps_free(v->kopfzeilen);
	v->kopfzeilen = kopie(t->kopfzeilen);
	if (v->kopfzeilen == NULL)
		return false;
	kopfzeilen_setzen(v->cl, t->kopfzeilen, false);
	/* Verbindungsaufbau: Ein Rechner, der nicht antwortet, hielte sonst einen
	 * von zwei Arbeitern 20 s fest */
	esp_http_client_set_timeout_ms(v->cl, 8000);
	return true;
}

/* Werbeblocker im Netz (Pi-hole, AdGuard, viele Router) nennen für gesperrte
 * Rechner die Adresse 0.0.0.0. Der Verbindungsversuch dorthin lief 8 s lang
 * ins Leere und hielt so die ganze Seite auf. */
static enum { FREI, GESPERRT, UNBEKANNT } gesperrt(const char *rechner)
{
	struct addrinfo hinweis, *ai = NULL, *a;
	bool nichts = true;
	memset(&hinweis, 0, sizeof hinweis);
	hinweis.ai_family = AF_INET;
	hinweis.ai_socktype = SOCK_STREAM;
	if (lwip_getaddrinfo(rechner, NULL, &hinweis, &ai) != 0 || ai == NULL)
		return UNBEKANNT;
	for (a = ai; a != NULL; a = a->ai_next)
		if (((const struct sockaddr_in *)(const void *)a->ai_addr)->sin_addr.s_addr != INADDR_ANY)
			nichts = false;
	lwip_freeaddrinfo(ai);
	return nichts ? GESPERRT : FREI;
}

static void ablauf(struct ns_transport *t)
{
	struct verbindung v = {0};
	struct ns_entpacker *e = NULL;
	char ursprung[160] = "";
	bool wieder, nochmal = true, tls = false;
	int64_t verbunden, geantwortet;
	esp_err_t r;
	char meldung[384];
	uint8_t *puffer;
	size_t geschrieben = 0, gesamt = 0, fenster_bytes = 0;
	int64_t beginn = esp_timer_get_time(), lesezeit = 0;
	int status;
	bool ganz = false;
	/* vor dem Merker für unerreichbare Rechner: der gälte nach dem
	 * Verbinden noch weiter */
	if (!ns_transport_wlan()) {
		ESP_LOGW(TAG, "kein WLAN: %.100s", t->url);
		melden(t, NS_T_FEHLER, 0, strcmp(t->methode, "POST") == 0 ?
		       SPRACHE("Kein WLAN. Das Formular wurde nicht gesendet.", "No Wi-Fi. The form was not sent.") :
		       SPRACHE("Kein WLAN. In den Einstellungen verbinden, dann lädt die Seite von selbst.",
			       "No Wi-Fi. Connect in Settings, then the page loads by itself."), NULL, 0);
		return;
	}
	while (heap_caps_get_free_size(MALLOC_CAP_INTERNAL) < RESERVE_INTERN) {
		ruhende_altern(0);
		if (t->abgebrochen || verwaist(t))
			return;
		if (esp_timer_get_time() - beginn > WARTE_INTERN_US) {
			ESP_LOGW(TAG, "zu wenig interner RAM (%u KB) - nicht verbunden: %s",
				 (unsigned)(heap_caps_get_free_size(MALLOC_CAP_INTERNAL) / 1024), t->url);
			melden(t, NS_T_FEHLER, 0, SPRACHE("Zu wenig Speicher für eine weitere Verbindung", "Not enough memory for another connection"), NULL, 0);
			return;
		}
		vTaskDelay(pdMS_TO_TICKS(100));
	}
	/* Z24: Rechner, der eben nicht erreichbar war: gleich scheitern */
	char rechner[128];
	{
		int port;
		bool tot = false;
		if (url_rechner(t->url, rechner, sizeof rechner, &port)) {
			/* (mit Benutzer in der Adresse: eigene Verbindung) */
			if (strchr(t->url, '@') == NULL)
				snprintf(ursprung, sizeof ursprung, "%s:%d %.5s", rechner, port, t->url);
			taskENTER_CRITICAL(&sperre);
			if (zuletzt_erklaert.zeit != 0 && esp_timer_get_time() - zuletzt_erklaert.zeit < TOT_US &&
			    zuletzt_erklaert.unerreichbar && zuletzt_erklaert.port == port &&
			    strcmp(zuletzt_erklaert.rechner, rechner) == 0) {
				snprintf(meldung, sizeof meldung, "%s", zuletzt_erklaert.meldung);
				tot = true;
			}
			taskEXIT_CRITICAL(&sperre);
		}
		if (tot) {
			ESP_LOGW(TAG, "nicht erreichbar (eben gescheitert): %.100s", t->url);
			melden(t, NS_T_FEHLER, 0, meldung, NULL, 0);
			return;
		}
	}
	/* (nur GET: Ein Formular schickt man nicht zweimal, falls der Server die
	 * Verbindung gerade schliesst) */
	wieder = ursprung[0] != '\0' && t->koerper_n == 0 && strcmp(t->methode, "GET") == 0 && ruhende_nehmen(ursprung, &v);
von_vorn:
	kopf_vergessen(t);
	/* (nicht für eine Verbindung, die schon offen ist) */
	r = wieder || ursprung[0] == '\0' ? FREI : gesperrt(rechner);
	if (r == GESPERRT) {
		snprintf(meldung, sizeof meldung,
			 SPRACHE("%s ist in diesem Netz gesperrt, zum Beispiel von einem Werbeblocker im Router.",
				 "%s is blocked in this network, for example by an ad blocker in the router."), rechner);
		ESP_LOGI(TAG, "gesperrt: %s", rechner);
		melden(t, NS_T_FEHLER, 0, meldung, NULL, 0);
		return;
	}
	if (r == UNBEKANNT)
		goto erklaeren;
	if (!anfrage_vorbereiten(&v, t, ursprung)) {
		verbindung_zu(&v);
		melden(t, NS_T_FEHLER, 0, SPRACHE("Abruf konnte nicht angelegt werden (Speicher)", "Could not create the request (memory)"), NULL, 0);
		return;
	}
	r = esp_http_client_open(v.cl, (int)t->koerper_n);
	verbunden = esp_timer_get_time();
	if (r != ESP_OK && wieder && !t->abgebrochen && !verwaist(t)) {
		wieder = false;
		verbindung_zu(&v);
		goto von_vorn;
	}
	if (r != ESP_OK) {
		int kode = 0, zertifikat = 0;
		esp_http_client_get_and_clear_last_tls_error(v.cl, &kode, &zertifikat);
		tls = kode != 0 || zertifikat != 0;
		/* Verbindung erst aufräumen (interner RAM), dann erklären */
		verbindung_zu(&v);
	erklaeren:
		if (t->abgebrochen || verwaist(t))
			return;
		if (verbindung_erklaeren(t, tls, nochmal, meldung, sizeof meldung)) {
			ESP_LOGW(TAG, "%s, neuer Versuch: %.100s", esp_err_to_name(r), t->url);
			nochmal = tls = false;
			goto von_vorn;
		}
		ESP_LOGW(TAG, "%s: %s", esp_err_to_name(r), meldung);
		melden(t, NS_T_FEHLER, 0, meldung, NULL, 0);
		return;
	}
	/* die Antwort darf länger brauchen */
	esp_http_client_set_timeout_ms(v.cl, 20000);
	while (geschrieben < t->koerper_n && !t->abgebrochen) {
		int n = esp_http_client_write(v.cl, (const char *)t->koerper + geschrieben, (int)(t->koerper_n - geschrieben));
		if (n <= 0)
			break;
		geschrieben += (size_t)n;
	}
	if (esp_http_client_fetch_headers(v.cl) < 0 && esp_http_client_get_status_code(v.cl) <= 0) {
		verbindung_zu(&v);
		/* der Server hat die ruhende Verbindung eben geschlossen */
		if (wieder && !t->abgebrochen && !verwaist(t) && esp_timer_get_time() - verbunden < 3 * 1000 * 1000) {
			wieder = false;
			goto von_vorn;
		}
		melden(t, NS_T_FEHLER, 0, SPRACHE("Keine Antwort vom Server", "No response from the server"), NULL, 0);
		return;
	}
	geantwortet = esp_timer_get_time();
	status = esp_http_client_get_status_code(v.cl);
	melden(t, NS_T_STATUS, status, NULL, NULL, 0);
	kopf_einreihen(t);
	melden(t, NS_T_KOPF_ENDE, 0, NULL, NULL, 0);
	puffer = neu(BLOCK);
	if (t->gepackt)
		e = ns_entpacker_neu(neu, heap_caps_free);
	if (puffer == NULL || (t->gepackt && e == NULL)) {
		melden(t, NS_T_FEHLER, 0, SPRACHE("Kein Speicher für den Abruf", "No memory for the request"), NULL, 0);
		goto ende;
	}
	for (;;) {
		int n;
		int64_t vor;
		if (!platz_abwarten(t))
			break;
		vor = esp_timer_get_time();
		n = esp_http_client_read(v.cl, (char *)puffer, BLOCK);
		lesezeit += esp_timer_get_time() - vor;
		if (n > 0)
			fenster_bytes += (size_t)n;
		if (lesezeit >= MIN_FENSTER_US) {
			if (fenster_bytes < MIN_BYTES) {
				ESP_LOGW(TAG, "Server zu langsam (%u Byte in %d s): %.100s", (unsigned)fenster_bytes,
					 (int)(MIN_FENSTER_US / 1000000), t->url);
				melden(t, NS_T_FEHLER, 0,
				       SPRACHE("Verbindung abgebrochen (Server sendet zu langsam)", "Connection aborted (server sends too slowly)"),
				       NULL, 0);
				goto ende;
			}
			lesezeit = 0;
			fenster_bytes = 0;
		}
		if (n > 0) {
			gesamt += (size_t)n;
			if (e == NULL ? !klartext(t, puffer, (size_t)n) : !ns_entpacken(e, puffer, (size_t)n, klartext, t)) {
				if (t->abgebrochen || verwaist(t))
					break;
				ESP_LOGW(TAG, "Daten nicht weitergegeben nach %u Byte: %.100s", (unsigned)gesamt, t->url);
				melden(t, NS_T_FEHLER, 0, SPRACHE("Verbindung abgebrochen (Daten beschädigt oder Speicher voll)",
								  "Connection aborted (damaged data or memory full)"), NULL, 0);
				goto ende;
			}
		} else if (n == 0) {
			/* Ende: alles laut Länge bzw. letzter Chunk da, oder ohne
			 * Länge und ohne Chunks bis zum Schliessen der Verbindung.
			 * Z24: eine mitten im Chunk geschlossene Verbindung galt
			 * vorher als vollständig (abgeschnittene Seite im Cache). */
			ganz = esp_http_client_is_complete_data_received(v.cl);
			if ((ganz || (esp_http_client_get_content_length(v.cl) <= 0 && !t->chunked)) &&
			    (e == NULL || gesamt == 0 || ns_entpacker_ganz(e)))
				break;
			/* Zeitüberschreitung beim Lesen */
			ESP_LOGW(TAG, "Lesen: Zeitüberschreitung nach %u Byte: %.100s", (unsigned)gesamt, t->url);
			melden(t, NS_T_FEHLER, 0, SPRACHE("Verbindung abgebrochen (Zeitüberschreitung)", "Connection aborted (timeout)"), NULL, 0);
			goto ende;
		} else {
			/* Q2.4: Ursache ins Log (vorher stand nur die Meldung im Browser) */
			ESP_LOGW(TAG, "Lesen: Fehler %d nach %u Byte: %.100s", n, (unsigned)gesamt, t->url);
			melden(t, NS_T_FEHLER, 0, SPRACHE("Verbindung abgebrochen (Fehler beim Lesen der Antwort)", "Connection aborted (error reading the response)"), NULL, 0);
			goto ende;
		}
	}
	ESP_LOGI(TAG, "%d, %u Byte%s, %lld ms (%s nach %lld, Antwort nach %lld): %.100s", status, (unsigned)gesamt, e != NULL ? " gepackt" : "",
		 (long long)((esp_timer_get_time() - beginn) / 1000), wieder ? "offen" : "verbunden", (long long)((verbunden - beginn) / 1000),
		 (long long)((geantwortet - beginn) / 1000), t->url);
	melden(t, NS_T_FERTIG, 0, NULL, NULL, 0);
	/* (eine ruhende Verbindung belegt rund 50 KB PSRAM) */
	if (ganz && ursprung[0] != '\0' && !t->abgebrochen && esp_http_client_is_persistent_connection(v.cl) &&
	    heap_caps_get_largest_free_block(MALLOC_CAP_SPIRAM) >= PSRAM_RESERVE / 2)
		ruhende_legen(&v);
ende:
	ns_entpacker_weg(e);
	heap_caps_free(puffer);
	verbindung_zu(&v);
}

/* Arbeiter: läuft für immer, nimmt eine Anfrage nach der anderen */
static void arbeiter(void *arg)
{
	(void)arg;
	bool ruhende = false;
	for (;;) {
		struct ns_transport *t;
		if (xSemaphoreTake(arbeit, ruhende ? pdMS_TO_TICKS(5000) : portMAX_DELAY) != pdTRUE) {
			ruhende = ruhende_altern(RUHEND_US);
			continue;
		}
		ruhende = true;
		for (;;) {
			bool voll;
			taskENTER_CRITICAL(&sperre);
			t = schlange_erster;
			voll = t != NULL && laufend >= PARALLEL;
			if (t != NULL && !voll) {
				schlange_erster = t->weiter;
				if (schlange_erster == NULL)
					schlange_letzter = NULL;
				t->stand = LAEUFT;
				t->seit = esp_timer_get_time();
				laufend++;
			}
			taskEXIT_CRITICAL(&sperre);
			if (!voll)
				break;
			/* (nur die Arbeiter über PARALLEL hinaus) */
			vTaskDelay(pdMS_TO_TICKS(20));
		}
		if (t == NULL)
			continue;
		if (!t->abgebrochen && !verwaist(t))
			ablauf(t);
		/* den Halter des Besitzers aus einer früheren Sitzung gibt
		 * ns_transport_neue_sitzung ab */
		loslassen(t);
	}
}

/* Warteschlange und Arbeiter beim ersten Abruf anlegen (aus dem einen
 * Browser-Faden, daher ohne weitere Sperre) */
static bool arbeiter_bereit(void)
{
	int soll;
	if (arbeit == NULL)
		arbeit = xSemaphoreCreateCountingStatic(0x7FFF, 0, &arbeit_speicher);
	taskENTER_CRITICAL(&sperre);
	soll = PARALLEL + (haengend < ERSATZ ? haengend : ERSATZ);
	taskEXIT_CRITICAL(&sperre);
	if (soll > PARALLEL && heap_caps_get_free_size(MALLOC_CAP_INTERNAL) < ERSATZ_INTERN)
		soll = PARALLEL;
	while (arbeiter_anzahl < soll) {
		if (xTaskCreateWithCaps(arbeiter, "ns_abruf", STAPEL, NULL, ABRUF_PRIO, NULL, MALLOC_CAP_SPIRAM) != pdPASS) {
			ESP_LOGE(TAG, "Arbeiter %d nicht angelegt", arbeiter_anzahl);
			break;
		}
		arbeiter_anzahl++;
	}
	return arbeiter_anzahl > 0;
}

/* Während NetSurf wartet: Hängen Arbeiter, während andere Abrufe anstehen? */
static void haengende_suchen(void)
{
	static int64_t zuletzt;
	const int64_t jetzt = esp_timer_get_time();
	bool ersatz = false;
	if (jetzt - zuletzt < 250 * 1000)
		return;
	zuletzt = jetzt;
	taskENTER_CRITICAL(&sperre);
	if (schlange_erster != NULL && laufend >= PARALLEL) {
		for (struct ns_transport *t = alle; t != NULL; t = t->alle_nach)
			if (t->stand == LAEUFT && t->seit != 0 && jetzt - t->seit > HAENGT_US)
				haengt_gesperrt(t);
		ersatz = haengend > 0;
	}
	taskEXIT_CRITICAL(&sperre);
	if (ersatz)
		arbeiter_bereit();
}

struct ns_transport *ns_transport_starten(const char *url, const char *methode, const char *kopfzeilen,
					  const void *koerper, size_t koerper_n, const char *agent)
{
	struct ns_transport *t;
	if (!arbeiter_bereit())
		return NULL;
	t = neu(sizeof *t);
	if (t == NULL)
		return NULL;
	t->halter = 2; /* NetSurf und Arbeiter */
	t->sitzung = sitzung;
	t->url = kopie(url);
	t->methode = kopie(methode);
	t->kopfzeilen = kopie(kopfzeilen ? kopfzeilen : "");
	t->agent = kopie(agent ? agent : "NetSurf");
	t->schluss = neu(sizeof *t->schluss);
	if (koerper_n > 0) {
		t->koerper = neu(koerper_n);
		if (t->koerper)
			memcpy(t->koerper, koerper, koerper_n);
	}
	t->koerper_n = t->koerper ? koerper_n : 0;
	/* Z24: scheitert die Kopie des POST-Körpers, nicht mit leerem Körper
	 * absenden */
	if (!t->url || !t->methode || !t->kopfzeilen || !t->agent || !t->schluss || (koerper_n > 0 && t->koerper == NULL)) {
		ESP_LOGE(TAG, "Abruf %s nicht gestartet (Speicher)", url);
		zerstoeren(t); /* noch in keiner Liste */
		return NULL;
	}
	taskENTER_CRITICAL(&sperre);
	if (schlange_letzter)
		schlange_letzter->weiter = t;
	else
		schlange_erster = t;
	schlange_letzter = t;
	t->alle_nach = alle;
	if (alle)
		alle->alle_vor = t;
	alle = t;
	taskEXIT_CRITICAL(&sperre);
	xSemaphoreGive(arbeit);
	return t;
}

enum ns_transport_art ns_transport_holen(struct ns_transport *t, struct ns_transport_ereignis *e)
{
	struct knoten *k = t->zuletzt;
	/* Z24: erst abhängen, dann freigeben (Zwangsbeenden dazwischen gab
	 * sonst beim nächsten Start ein zweites Mal frei) */
	t->zuletzt = NULL;
	knoten_frei(k);
	taskENTER_CRITICAL(&sperre);
	k = t->erster;
	if (k != NULL) {
		t->erster = k->next;
		if (t->erster == NULL)
			t->letzter = NULL;
		if (k->e.art == NS_T_DATEN)
			t->wartend -= k->e.n;
	}
	taskEXIT_CRITICAL(&sperre);
	if (k == NULL) {
		haengende_suchen();
		memset(e, 0, sizeof *e);
		return NS_T_NICHTS;
	}
	t->zuletzt = k;
	*e = k->e;
	return e->art;
}

void ns_transport_freigeben(struct ns_transport *t)
{
	bool weg = false;
	t->abgebrochen = true;
	/* Flag und Zähler zusammen: sonst gäbe der Sitzungswechsel ein zweites
	 * Mal ab */
	taskENTER_CRITICAL(&sperre);
	if (!t->besitzer_weg) {
		t->besitzer_weg = true;
		haengt_gesperrt(t);
		weg = abgeben_gesperrt(t);
	}
	taskEXIT_CRITICAL(&sperre);
	if (weg)
		zerstoeren(t);
}
