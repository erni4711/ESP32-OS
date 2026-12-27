/* ESP32-OS (W9): lädt eine Datei per HTTP vollständig herunter und
 * speichert sie – geschrieben gegen die KolibriOS-Netzwerk-API (libc.obj
 * <sys/socket.h>, network.obj <clayer/network.h>), wie ein KolibriOS-
 * Downloader. Ausgabe: Kopf, Inhaltslänge, Content-Length, Prüfsumme.
 * GPL-2.0 wie ESP32-OS. */
#include <clayer/network.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Text in der Sprache des Systems (kolibri/src/ctext.rs) */
extern const char* esp32os_t(const char* en, const char* de);

static const char* HOST = "kolibrios.org";
static const char* PFAD = "/en/";
static const char* ZIEL = "/rd/1/laden.html";

int main(void)
{
    struct addrinfo* ai = NULL;
    printf("http://%s%s\n", HOST, PFAD);
    if (getaddrinfo(HOST, "80", 0, &ai) != 0 || !ai) {
        printf(esp32os_t("%s not found. Is Wi-Fi connected?\n", "%s nicht gefunden. Ist das WLAN verbunden?\n"), HOST);
        exit(1);
    }
    int s = socket(AF_INET4, SOCK_STREAM, IPPROTO_TCP);
    if (s == -1 || connect(s, ai->ai_addr, ai->ai_addrlen) != 0) {
        printf(esp32os_t("Connection failed (%d)\n", "Verbindung fehlgeschlagen (%d)\n"), errno);
        freeaddrinfo(ai);
        exit(1);
    }
    freeaddrinfo(ai);
    char anfrage[256];
    sprintf(anfrage, "GET %s HTTP/1.0\r\nHost: %s\r\nUser-Agent: ESP32-OS netz_laden\r\nConnection: close\r\n\r\n", PFAD, HOST);
    if (send(s, anfrage, strlen(anfrage), MSG_NOFLAG) == -1) {
        printf(esp32os_t("Sending failed (%d)\n", "Senden fehlgeschlagen (%d)\n"), errno);
        close(s);
        exit(1);
    }
    FILE* f = fopen(ZIEL, "wb");
    if (!f) {
        printf(esp32os_t("%s can't be written\n", "%s nicht beschreibbar\n"), ZIEL);
        close(s);
        exit(1);
    }
    /* Kopf bis zur Leerzeile sammeln, danach alles in die Datei */
    static char kopf[4096];
    int kopf_n = 0, im_inhalt = 0, empfaenge = 0;
    long inhalt = 0, laenge = -1;
    unsigned long summe = 0;
    char puffer[1024];
    int n;
    while ((n = recv(s, puffer, sizeof puffer, MSG_NOFLAG)) > 0) {
        empfaenge++;
        int i = 0;
        while (!im_inhalt && i < n) {
            if (kopf_n < (int)sizeof kopf - 1) kopf[kopf_n++] = puffer[i];
            i++;
            if (kopf_n >= 4 && memcmp(kopf + kopf_n - 4, "\r\n\r\n", 4) == 0) {
                kopf[kopf_n] = 0;
                im_inhalt = 1;
                char* cl = strstr(kopf, "Content-Length:");
                if (cl) laenge = atol(cl + 15);
            }
        }
        if (im_inhalt && i < n) {
            fwrite(puffer + i, 1, n - i, f);
            for (int k = i; k < n; k++) summe = summe * 31 + (unsigned char)puffer[k];
            inhalt += n - i;
        }
    }
    fclose(f);
    close(s);
    char* zeile_ende = strstr(kopf, "\r\n");
    if (zeile_ende) *zeile_ende = 0;
    int ganz = inhalt > 0 && (laenge < 0 || inhalt == laenge);
    printf(ganz ? esp32os_t("%s\n%ld bytes saved: %s\n", "%s\n%ld Byte gespeichert: %s\n")
                : esp32os_t("%s\nIncomplete, only %ld bytes: %s\n", "%s\nNicht ganz geladen, nur %ld Byte: %s\n"),
           kopf, inhalt, ZIEL);
    /* ins Protokoll, zum Vergleichen */
    debug_printf("netz_laden: %s | %d Empfaenge, Inhalt %ld Byte, Content-Length %ld, Summe %08lx -> %s\n",
           kopf_n ? kopf : "(kein Kopf)", empfaenge, inhalt, laenge, summe & 0xFFFFFFFFul,
           (laenge >= 0 && inhalt == laenge) ? "VOLLSTAENDIG" : "UNVOLLSTAENDIG");
    exit(ganz ? 0 : 1);
}
