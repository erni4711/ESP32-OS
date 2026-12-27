/* ESP32-OS, B1: Neustart von NetSurf als Programm. Programme teilen den
 * Adressraum; statische Daten (z. B. die Operationstabelle `guit`, die
 * Zeichenketten-Tabelle von libwapcaplet, Merker wie `fb_complete`) würden
 * ein Programmende überleben und beim nächsten Start auf freigegebenen
 * Speicher zeigen. Darum liegen alle beschreibbaren statischen Daten der
 * NetSurf-Bibliotheken in einem Abschnitt (compat/gemeinsam/ns_programm.h), der beim
 * ersten Start gesichert und bei jedem weiteren Start zurückgespielt wird.
 *
 * Diese Datei wird OHNE ns_programm.h übersetzt: die Sicherung selbst liegt
 * ausserhalb des Abschnitts und im Speicher des Systems (nicht im Heap des
 * Programms, der beim Ende verschwindet).
 *
 * PC (clang-cl/MSVC): Der Linker ordnet gleichnamige Abschnitte nach dem
 * Teil hinter '$': .nsd$a < .nsd$m (Daten) < .nsd$z, ebenso .nsb.
 * Board (GCC): Linker-Fragment mit SURROUND(netsurf_daten/netsurf_bss) –
 * die Grenzen heissen dort _netsurf_daten_start/_end usw. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#if defined(_MSC_VER)
#pragma section(".nsd$a", read, write)
#pragma section(".nsd$z", read, write)
#pragma section(".nsb$a", read, write)
#pragma section(".nsb$z", read, write)
__declspec(allocate(".nsd$a")) static volatile char daten_a = 1;
__declspec(allocate(".nsd$z")) static volatile char daten_z = 1;
__declspec(allocate(".nsb$a")) static volatile char bss_a = 1;
__declspec(allocate(".nsb$z")) static volatile char bss_z = 1;
#define DATEN_ANFANG ((uint8_t *)&daten_a + 1)
#define DATEN_ENDE ((uint8_t *)&daten_z)
#define BSS_ANFANG ((uint8_t *)&bss_a + 1)
#define BSS_ENDE ((uint8_t *)&bss_z)
#define SICHERUNG_HOLEN(n) malloc(n)
#else
extern uint8_t _netsurf_daten_start[], _netsurf_daten_end[];
extern uint8_t _netsurf_bss_start[], _netsurf_bss_end[];
#define DATEN_ANFANG _netsurf_daten_start
#define DATEN_ENDE _netsurf_daten_end
#define BSS_ANFANG _netsurf_bss_start
#define BSS_ENDE _netsurf_bss_end
#include "esp_heap_caps.h"
#define SICHERUNG_HOLEN(n) heap_caps_malloc((n), MALLOC_CAP_SPIRAM)
#endif

static uint8_t *sicherung;
static size_t daten_n, bss_n;

/* Offene Dateien (fopen/fclose aus ns_programm.h). Endet der Browser hart
 * („Speicher voll“, Task-Manager), schliesst sie niemand; am Board bliebe je
 * Datei einer der acht Plätze von /daten bis zum Neustart belegt.
 *
 * Eine zum Schreiben geöffnete Datei trägt beim Schliessen Anfang und Länge
 * in ihren alten Verzeichniseintrag ein, ohne nachzusehen, wem er inzwischen
 * gehört: Hat der Nutzer den halben Download gelöscht, wäre es der einer
 * anderen Datei. Darum merkt sich `geschrieben` ihren Pfad; geschlossen wird
 * nur, solange sie dort noch leer steht. */
static FILE *offen[8];
#define GESCHRIEBEN 4
static struct {
	const FILE *f;
	char pfad[200];
} *geschrieben; /* Speicher des Systems, ab dem ersten Start */

static int pfad_index(const FILE *f)
{
	for (int i = 0; geschrieben != NULL && i < GESCHRIEBEN; i++)
		if (geschrieben[i].f == f)
			return i;
	return -1;
}

FILE *ns_fopen(const char *pfad, const char *art)
{
	FILE *f = fopen(pfad, art);
	for (int i = 0; f != NULL && i < 8; i++)
		if (offen[i] == NULL) {
			offen[i] = f;
			break;
		}
	if (f != NULL && art[0] != 'r') {
		int i = pfad_index(NULL);
		/* (kein Platz dafür: Dann bleibt sie im Notfall offen) */
		if (i >= 0 && strlen(pfad) < sizeof(geschrieben[i].pfad)) {
			strcpy(geschrieben[i].pfad, pfad);
			geschrieben[i].f = f;
		} else {
			for (i = 0; i < 8; i++)
				if (offen[i] == f)
					offen[i] = NULL;
		}
	}
	return f;
}

int ns_fclose(FILE *f)
{
	for (int i = 0; i < 8; i++)
		if (offen[i] == f)
			offen[i] = NULL;
	int i = pfad_index(f);
	if (i >= 0)
		geschrieben[i].f = NULL;
	return fclose(f);
}

static void dateien_schliessen(void)
{
	for (int i = 0; i < 8; i++) {
		FILE *f = offen[i];
		offen[i] = NULL;
		if (f == NULL)
			continue;
		int p = pfad_index(f);
		if (p >= 0) {
			struct stat st;
			geschrieben[p].f = NULL;
			if (stat(geschrieben[p].pfad, &st) != 0 || st.st_size != 0)
				continue;
		}
#if !defined(_MSC_VER)
		/* mitten im Schreiben angehalten: Die Sperre geht nie mehr auf */
		if (ftrylockfile(f) != 0)
			continue;
		funlockfile(f);
#endif
		fclose(f);
	}
}

/* Beim Start des Programms: erstes Mal sichern, sonst zurückspielen.
 * Auch BSS wird gesichert statt genullt: Konstruktoren vor main (z. B.
 * die Flächen-Anmeldung von libnsfb, NSFB_SURFACE_DEF) haben dort schon
 * eingetragen. Liefert die Grösse (Daten + BSS) oder 0 bei Fehler. */
size_t ns_programm_daten_start(void)
{
	dateien_schliessen();
	if (geschrieben == NULL) {
		geschrieben = SICHERUNG_HOLEN(GESCHRIEBEN * sizeof(*geschrieben));
		if (geschrieben != NULL)
			memset(geschrieben, 0, GESCHRIEBEN * sizeof(*geschrieben));
	}
	if (sicherung == NULL) {
		daten_n = (size_t)(DATEN_ENDE - DATEN_ANFANG);
		bss_n = (size_t)(BSS_ENDE - BSS_ANFANG);
		/* leerer Rahmen = Linker-Fragment greift nicht: NetSurf liefe ohne
		 * Neustart-Schutz, darum gar nicht */
		if (daten_n == 0 || bss_n == 0)
			return 0;
		sicherung = SICHERUNG_HOLEN(daten_n + bss_n + 1);
		if (sicherung == NULL)
			return 0;
		memcpy(sicherung, DATEN_ANFANG, daten_n);
		memcpy(sicherung + daten_n, BSS_ANFANG, bss_n);
	} else {
		memcpy(DATEN_ANFANG, sicherung, daten_n);
		memcpy(BSS_ANFANG, sicherung + daten_n, bss_n);
	}
	return daten_n + bss_n;
}
