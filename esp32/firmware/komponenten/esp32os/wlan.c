// ESP32-OS: WLAN über den ESP32-C6 (esp_hosted per SDIO, esp_wifi_remote
// stellt die normale esp_wifi-API auf dem P4 bereit). Schmale C-Schnittstelle
// für Rust (src/wlan.rs). Zugangsdaten werden nie ins Log geschrieben.

#include <stdlib.h>
#include <string.h>
#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_wifi.h"
#include "esp_wifi_he.h"
#include "esp_timer.h"
#include "esp_netif_sntp.h"
#include "esp_netif_net_stack.h"
#include "lwip/netif.h"
#include "esp_hosted.h"
#include "esp_hosted_ota.h"
#include "eh_host_event.h"
#include "eh_host_port_power.h"
#include "mbedtls/sha256.h"
#include "eh_common_fw_version.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/event_groups.h"

static const char *TAG = "wlan";
static esp_netif_t *netz;
static volatile int verbunden;     // 1 = IP erhalten
static volatile int verbindet;     // Verbindungsaufbau läuft
// Z21: Beginn des Verbindungsaufbaus – ohne Ergebnis nach VERBINDET_MAX gilt
// er als gescheitert (ging ein Ereignis verloren, blieb „verbindet“ stehen,
// und der Kern verband nie wieder von selbst)
static int64_t verbindet_seit;
#define VERBINDET_MAX_US 45000000
static volatile int letzter_grund; // Grund der letzten Trennung
// Eigener Grund: am Zugangspunkt angemeldet, aber noch keine Adresse
// (kern::wlan::KEINE_ADRESSE)
#define GRUND_KEINE_ADRESSE 1000
static volatile int gestartet;
// iTWT (W5): 1 = vereinbart, -1 = abgelehnt, 0 = keine
static volatile int itwt_status;
// Die nächste Trennung haben wir selbst ausgelöst (neues Verbinden, während
// noch verbunden oder ein Versuch lief): nicht als Fehlschlag des neuen
// Auftrags werten – höchstens ein Ereignis, höchstens 3 s danach.
static volatile int eigene_trennung;
static volatile int64_t eigene_trennung_zeit;
// Signal/Kanal/PHY zwischengespeichert (Abfrage geht über SDIO zum C6)
static int64_t ap_zeit;
static int ap_rssi, ap_kanal, ap_phy;
// Z88: so alt darf das Signal höchstens sein (µs); die WLAN-Karte misst öfter
volatile int esp32os_signal_alter = 3000000;
// Ältere C6-Firmware kennt die Abfrage des ausgehandelten PHY-Modus nicht
// (wartet 5 s auf eine Antwort). Erst fragen, wenn die Versionsabfrage
// beantwortet wurde (gleiche RPC-Generation); bis dahin gilt, was der
// Zugangspunkt kann.
static volatile int version_geprueft;
static volatile int phymode_geht;

// Der Funkteil antwortet nicht mehr (Meldung von esp_hosted). Früher startete
// dann das ganze Gerät neu, und was nicht gesichert war, war weg; jetzt
// startet src/wlan.rs nur ihn neu (esp32os_wlan_neu_starten).
static volatile int ausgefallen;
// So viele Aufträge an den Funkteil laufen gerade; im Neustart keiner.
static int auftraege;
static volatile int im_neustart;
static portMUX_TYPE auftrag_sperre = portMUX_INITIALIZER_UNLOCKED;

static bool auftrag_beginnen(void) {
    taskENTER_CRITICAL(&auftrag_sperre);
    bool geht = !im_neustart && !ausgefallen;
    if (geht) auftraege++;
    taskEXIT_CRITICAL(&auftrag_sperre);
    return geht;
}

static void auftrag_fertig(void) {
    taskENTER_CRITICAL(&auftrag_sperre);
    auftraege--;
    taskEXIT_CRITICAL(&auftrag_sperre);
}

static void funkteil(void *arg, esp_event_base_t basis, int32_t id, void *daten) {
    if (id == EH_HOST_EVENT_TRANSPORT_FAILURE && gestartet) ausgefallen = 1;
}

int esp32os_wlan_ausgefallen(void) {
    return ausgefallen;
}

static void ereignis(void *arg, esp_event_base_t basis, int32_t id, void *daten) {
    if (basis == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        wifi_event_sta_disconnected_t *d = daten;
        // Z21: nur die Abmeldung selbst (Grund 8) verschlucken – war das alte
        // Netz schon weg, kam sie nie, und das Fehlerereignis des neuen
        // Versuchs ging verloren
        if (eigene_trennung && d->reason == WIFI_REASON_ASSOC_LEAVE
            && esp_timer_get_time() - eigene_trennung_zeit < 3000000) {
            eigene_trennung = 0;
            ESP_LOGI(TAG, "alte Verbindung beendet (Grund %d)", d->reason);
            return;
        }
        eigene_trennung = 0;
        verbunden = 0;
        verbindet = 0;
        letzter_grund = d->reason;
        ap_zeit = 0;
        ESP_LOGW(TAG, "getrennt, Grund %d", d->reason);
    } else if (basis == WIFI_EVENT && id == WIFI_EVENT_STA_CONNECTED) {
        ESP_LOGI(TAG, "mit dem Zugangspunkt verbunden");
        // gilt, bis die Adresse da ist oder eine Trennung einen Grund nennt
        letzter_grund = GRUND_KEINE_ADRESSE;
    } else if (basis == WIFI_EVENT && id == WIFI_EVENT_ITWT_SETUP) {
        wifi_event_sta_itwt_setup_t *e = daten;
        itwt_status = e->status == 1 ? 1 : -1;
        // Wachintervall = Mantisse · 2^Exponent µs
        unsigned long invl = (unsigned long)e->config.wake_invl_mant << e->config.wake_invl_expn;
        ESP_LOGI(TAG, "iTWT: Einrichtung %s (Status %d, Grund %d, Fluss %d, Intervall %lu us, Wachdauer %d x 256 us)",
                 e->status == 1 ? "ok" : "abgelehnt", (int)e->status, e->reason, e->config.flow_id, invl,
                 e->config.min_wake_dura);
    } else if (basis == WIFI_EVENT && id == WIFI_EVENT_ITWT_TEARDOWN) {
        itwt_status = 0;
        ESP_LOGI(TAG, "iTWT: abgebaut");
    } else if (basis == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        ip_event_got_ip_t *e = daten;
        ESP_LOGI(TAG, "IP " IPSTR, IP2STR(&e->ip_info.ip));
        // Ersatz-Namensserver (24.11.): liefert das Netz keinen oder einen
        // stummen DNS-Server, fragt lwIP nach den eigenen Versuchen 1.1.1.1.
        // DHCP überschreibt nur Haupt- und Zweitserver, nicht diesen.
        esp_netif_dns_info_t ersatz = {0};
        ersatz.ip.type = ESP_IPADDR_TYPE_V4;
        ersatz.ip.u_addr.ip4.addr = ESP_IP4TOADDR(1, 1, 1, 1);
        esp_netif_set_dns_info(e->esp_netif, ESP_NETIF_DNS_FALLBACK, &ersatz);
        verbunden = 1;
        verbindet = 0;
        letzter_grund = 0;
    }
}

// Netz, das der Funkteil (C6) selbst im Flash hatte: von einer früheren
// Firmware oder der des Herstellers.
static char mitgebracht_ssid[33];
static char mitgebracht_passwort[65];

// Der C6 verbindet sich beim Start von selbst mit dem Netz aus seinem eigenen
// Flash: Die Oberfläche kannte dann keinen Namen („nicht verbunden“ trotz
// Verbindung), und „Vergessen“ wirkte nur bis zum nächsten Einschalten. Darum
// einmal herausholen und dort löschen; ab dann gilt nur die Liste von
// kern::wlan. Vor esp_wifi_start, sonst verbindet er sich schon.
static void eigenes_netz_holen(void) {
    wifi_config_t c;
    memset(&c, 0, sizeof c);
    if (esp_wifi_get_config(WIFI_IF_STA, &c) != ESP_OK || !c.sta.ssid[0]) return;
    memcpy(mitgebracht_ssid, c.sta.ssid, sizeof c.sta.ssid);
    memcpy(mitgebracht_passwort, c.sta.password, sizeof c.sta.password);
    memset(&c, 0, sizeof c);
    esp_err_t r = esp_wifi_set_storage(WIFI_STORAGE_FLASH);
    if (r == ESP_OK) r = esp_wifi_set_config(WIFI_IF_STA, &c);
    esp_err_t s = esp_wifi_set_storage(WIFI_STORAGE_RAM);
    ESP_LOGI(TAG, "Netz aus dem Speicher des Funkteils geholt, dort gelöscht: %s", esp_err_to_name(r != ESP_OK ? r : s));
}

// Dieses Netz abholen (33 und 65 Byte). 1 = es gab eines.
int esp32os_wlan_mitgebracht(char *ssid, char *passwort) {
    int da = mitgebracht_ssid[0] != 0;
    memcpy(ssid, mitgebracht_ssid, sizeof mitgebracht_ssid);
    memcpy(passwort, mitgebracht_passwort, sizeof mitgebracht_passwort);
    memset(mitgebracht_ssid, 0, sizeof mitgebracht_ssid);
    memset(mitgebracht_passwort, 0, sizeof mitgebracht_passwort);
    return da;
}

// Transport zum C6 (SDIO): setzt den C6 zurück und wartet auf ihn
static esp_err_t transport_starten(void) {
    int h = esp_hosted_init();
    if (h != 0) {
        ESP_LOGE(TAG, "esp_hosted_init: %d", h);
        return ESP_FAIL;
    }
    h = esp_hosted_connect_to_slave();
    if (h != 0) {
        ESP_LOGE(TAG, "esp_hosted_connect_to_slave: %d", h);
        return ESP_FAIL;
    }
    return ESP_OK;
}

// Der Funkteil reagiert nicht mehr: nur ihn neu starten, das Gerät läuft
// weiter (danach verbindet kern::wlan von selbst wieder). 0 = ok.
int esp32os_wlan_neu_starten(void) {
    if (!gestartet) return ESP_ERR_INVALID_STATE;
    im_neustart = 1;
    // laufende Aufträge zu Ende gehen lassen (ohne Antwort 5 s je Abfrage)
    for (int i = 0; i < 400 && auftraege > 0; i++) vTaskDelay(pdMS_TO_TICKS(50));
    if (auftraege > 0) {
        im_neustart = 0;
        ESP_LOGE(TAG, "Funkteil: %d Aufträge hängen", auftraege);
        return ESP_ERR_TIMEOUT;
    }
    // wie nach einer Trennung: Offene Verbindungen der Programme enden, und
    // lwIP schickt nichts mehr
    verbunden = verbindet = 0;
    itwt_status = 0;
    ap_zeit = 0;
    eigene_trennung = 0;
    wifi_event_sta_disconnected_t d = {.reason = WIFI_REASON_BEACON_TIMEOUT};
    esp_event_post(WIFI_EVENT, WIFI_EVENT_STA_DISCONNECTED, &d, sizeof d, pdMS_TO_TICKS(1000));
    esp_event_post(WIFI_EVENT, WIFI_EVENT_STA_STOP, NULL, 0, pdMS_TO_TICKS(1000));
    vTaskDelay(pdMS_TO_TICKS(200));
    int h = esp_hosted_deinit();
    if (h != 0) ESP_LOGW(TAG, "esp_hosted_deinit: %d", h);
    ausgefallen = 0;
    esp_err_t r = transport_starten();
    if (r == ESP_OK) {
        wifi_init_config_t cfg = WIFI_INIT_CONFIG_DEFAULT();
        r = esp_wifi_init(&cfg);
    }
    if (r == ESP_OK) r = esp_wifi_set_storage(WIFI_STORAGE_RAM);
    if (r == ESP_OK) r = esp_wifi_set_mode(WIFI_MODE_STA);
    if (r == ESP_OK) r = esp_wifi_start();
    if (r != ESP_OK) ausgefallen = 1;
    im_neustart = 0;
    return r;
}

// Entwicklung (Autopilot `!wlan kaputt`): den Funkteil im Betrieb
// zurücksetzen, als wäre er abgestürzt.
void esp32os_wlan_test_ausfall(void) {
    eh_host_port_reset_slave();
}

// Schläft der Funkteil zwischen den Paketen (0 = nie, 1 = bis zum nächsten
// Signal des Zugangspunkts)? Rückgabe: die Einstellung vorher, < 0 = Fehler.
// Pakete, die seit der letzten Frage ankamen (auch Antworten auf das, was
// hinausging): Wird gerade etwas übertragen?
static volatile uint32_t pakete;
static netif_input_fn eingang;

static err_t eingang_zaehlen(struct pbuf *p, struct netif *n) {
    pakete++;
    return eingang(p, n);
}

int esp32os_wlan_pakete(void) {
    uint32_t n = pakete;
    pakete = 0;
    struct netif *f = netz ? esp_netif_get_netif_impl(netz) : NULL;
    if (f && f->input && f->input != eingang_zaehlen) {
        eingang = f->input;
        f->input = eingang_zaehlen;
    }
    return (int)n;
}

int esp32os_wlan_pausen(int an) {
    if (!auftrag_beginnen()) return -ESP_ERR_WIFI_NOT_STARTED;
    wifi_ps_type_t vorher = WIFI_PS_NONE;
    esp_err_t r = esp_wifi_get_ps(&vorher);
    if (r == ESP_OK) r = esp_wifi_set_ps(an ? WIFI_PS_MIN_MODEM : WIFI_PS_NONE);
    auftrag_fertig();
    return r == ESP_OK ? (int)vorher : -r;
}

// Netz, Ereignisse und WLAN (Station) starten. 0 = ok.
int esp32os_wlan_start(void) {
    if (gestartet) return 0;
    // esp_hosted protokolliert beim Setzen der Konfiguration die SSID
    // (eh_host_wifi.c, Stufe Info) – Zugangsdaten gehören nicht ins Log (W0).
    esp_log_level_set("eh_wifi", ESP_LOG_WARN);
    esp_err_t r = transport_starten();
    if (r != ESP_OK) return r;
    r = esp_netif_init();
    if (r != ESP_OK) return r;
    r = esp_event_loop_create_default();
    if (r != ESP_OK && r != ESP_ERR_INVALID_STATE) return r;
    netz = esp_netif_create_default_wifi_sta();
    wifi_init_config_t cfg = WIFI_INIT_CONFIG_DEFAULT();
    r = esp_wifi_init(&cfg);
    if (r != ESP_OK) return r;
    esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, ereignis, NULL);
    esp_event_handler_register(EH_HOST_EVENT, ESP_EVENT_ANY_ID, funkteil, NULL);
    esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, ereignis, NULL);
    r = esp_wifi_set_storage(WIFI_STORAGE_RAM);
    if (r != ESP_OK) return r;
    r = esp_wifi_set_mode(WIFI_MODE_STA);
    if (r != ESP_OK) return r;
    eigenes_netz_holen();
    r = esp_wifi_start();
    if (r == ESP_OK) gestartet = 1;
    return r;
}

// C2 (W2): eigene C6-Firmware vom P4 aus schreiben (esp_hosted-OTA: der C6
// schreibt in seinen freien App-Platz, die laufende Firmware bleibt
// unberührt). Danach „activate“ (ab C6-Firmware 2.6; ältere schalten schon
// bei „end“ um). Rückgabe 0 = geschrieben, < 0 = Schritt gescheitert (die
// alte Firmware bleibt aktiv).
int esp32os_c6_ota(const uint8_t *bild, uint32_t n, int alte_firmware) {
    unsigned char sha[32];
    char hex[65];
    mbedtls_sha256(bild, n, sha, 0);
    for (int i = 0; i < 32; i++) sprintf(hex + 2 * i, "%02x", sha[i]);
    ESP_LOGW(TAG, "C6-Update: %lu Byte, SHA-256 %s", (unsigned long)n, hex);
    esp_err_t r = esp_hosted_cp_ota_begin();
    if (r != ESP_OK) {
        ESP_LOGE(TAG, "C6-Update: begin abgelehnt (%s) – alte Firmware bleibt", esp_err_to_name(r));
        return -1;
    }
    uint32_t schritt = n / 10 + 1, naechste = schritt;
    for (uint32_t o = 0; o < n;) {
        uint32_t k = n - o > 1024 ? 1024 : n - o;
        r = esp_hosted_cp_ota_write(bild + o, k);
        if (r != ESP_OK) {
            ESP_LOGE(TAG, "C6-Update: write bei %lu abgelehnt (%s) – alte Firmware bleibt", (unsigned long)o, esp_err_to_name(r));
            return -2;
        }
        o += k;
        if (o >= naechste) {
            ESP_LOGW(TAG, "C6-Update: %lu %%", (unsigned long)((uint64_t)o * 100 / n));
            naechste += schritt;
        }
    }
    r = esp_hosted_cp_ota_end();
    if (r != ESP_OK) {
        ESP_LOGE(TAG, "C6-Update: end abgelehnt (%s) – Abbild ungültig, alte Firmware bleibt", esp_err_to_name(r));
        return -3;
    }
    r = esp_hosted_cp_ota_activate();
    if (r != ESP_OK && !alte_firmware) {
        /* ab C6-Firmware 2.6 schaltet erst activate um (Review 24.11.) */
        ESP_LOGE(TAG, "C6-Update: activate abgelehnt (%s) – nicht umgeschaltet, alte Firmware bleibt", esp_err_to_name(r));
        return -4;
    }
    ESP_LOGW(TAG, "C6-Update: geschrieben, activate: %s%s", esp_err_to_name(r),
             alte_firmware ? " (alte C6-Firmware ohne activate: end hat umgeschaltet)" : "");
    return 0;
}

// Versionen von Host (esp_hosted auf dem P4) und Koprozessor (C6) ins Log
// und an Rust (W2: Versionsgleichheit). Rückgabe 0 = C6-Version gelesen.
int esp32os_wlan_versionen(uint32_t *host, uint32_t *cp, char *cp_ziel, int ziel_len) {
    *host = (PROJECT_VERSION_MAJOR_1 << 16) | (PROJECT_VERSION_MINOR_1 << 8) | PROJECT_VERSION_PATCH_1;
    esp_hosted_coprocessor_fwver_t v;
    memset(&v, 0, sizeof v);
    int r = ESP_FAIL;
    if (auftrag_beginnen()) {
        r = esp_hosted_get_coprocessor_fwversion(&v);
        auftrag_fertig();
    }
    *cp = r == 0 ? ((v.major1 & 0xff) << 16) | ((v.minor1 & 0xff) << 8) | (v.patch1 & 0xff) : 0;
    phymode_geht = r == 0;
    version_geprueft = 1;
    ap_zeit = 0;
    // Ziel steht fest (Board: C6); eine weitere RPC-Abfrage kennt alte
    // C6-Firmware ohnehin nicht.
    if (cp_ziel && ziel_len > 0) {
        strncpy(cp_ziel, CONFIG_ESP_HOSTED_IDF_SLAVE_TARGET, (size_t)ziel_len - 1);
        cp_ziel[ziel_len - 1] = 0;
    }
    ESP_LOGI(TAG, "esp_hosted Host %d.%d.%d, Koprozessor %s Firmware %lu.%lu.%lu (Abfrage %d)",
             PROJECT_VERSION_MAJOR_1, PROJECT_VERSION_MINOR_1, PROJECT_VERSION_PATCH_1,
             cp_ziel && cp_ziel[0] ? cp_ziel : "?", (unsigned long)v.major1, (unsigned long)v.minor1,
             (unsigned long)v.patch1, r);
    return r;
}

// Mit einem Netz verbinden (WPA2/WPA3, PMF wenn möglich). 0 = Auftrag ok.
// `kanal`: Dort war das Netz zuletzt (0 = unbekannt). Die Suche beginnt dann
// dort und nimmt den ersten Treffer, statt 3 s lang alle Kanäle abzuhören;
// ist es nicht mehr dort, geht sie die anderen durch.
static esp_err_t verbinden_innen(const char *ssid, const char *passwort, int kanal) {
    wifi_config_t c;
    memset(&c, 0, sizeof c);
    strncpy((char *)c.sta.ssid, ssid, sizeof c.sta.ssid);
    strncpy((char *)c.sta.password, passwort, sizeof c.sta.password);
    c.sta.threshold.authmode = passwort[0] ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN;
    c.sta.pmf_cfg.capable = true;
    c.sta.pmf_cfg.required = false;
    c.sta.sae_pwe_h2e = WPA3_SAE_PWE_BOTH;
    c.sta.scan_method = kanal > 0 ? WIFI_FAST_SCAN : WIFI_ALL_CHANNEL_SCAN;
    c.sta.channel = kanal > 0 ? (uint8_t)kanal : 0;
    c.sta.sort_method = WIFI_CONNECT_AP_BY_SIGNAL;
    // Ein zweiter Versuch im Treiber (kurze Störungen beim Handshake)
    c.sta.failure_retry_cnt = 1;
    // Zustand zuerst umstellen: wer währenddessen fragt, sieht den neuen
    // Auftrag („verbindet“) und nicht mehr die alte Verbindung
    int vorher = verbunden || verbindet;
    verbindet_seit = esp_timer_get_time();
    verbindet = 1;
    verbunden = 0;
    letzter_grund = 0;
    ap_zeit = 0;
    if (vorher) {
        eigene_trennung_zeit = esp_timer_get_time();
        eigene_trennung = 1;
        esp_wifi_disconnect();
    }
    esp_err_t r = esp_wifi_set_config(WIFI_IF_STA, &c);
    if (r != ESP_OK) {
        verbindet = 0;
        return r;
    }
    r = esp_wifi_connect();
    if (r != ESP_OK) verbindet = 0;
    return r;
}

int esp32os_wlan_verbinden(const char *ssid, const char *passwort, int kanal) {
    if (!auftrag_beginnen()) return ESP_ERR_WIFI_NOT_STARTED;
    esp_err_t r = verbinden_innen(ssid, passwort, kanal);
    auftrag_fertig();
    return r;
}

int esp32os_wlan_trennen(void) {
    eigene_trennung = 0;
    verbunden = 0;
    verbindet = 0;
    ap_zeit = 0;
    if (!auftrag_beginnen()) return ESP_ERR_WIFI_NOT_STARTED;
    esp_err_t r = esp_wifi_disconnect();
    auftrag_fertig();
    return r;
}

// Zustand für die Oberfläche. ip = IPv4 (Netzwerk-Bytefolge), rssi in dBm,
// phy: Bit 0 = b, 1 = g, 2 = n, 3 = ax (HE).
typedef struct {
    int bereit;
    int verbindet;
    int verbunden;
    unsigned int ip;
    int rssi;
    int kanal;
    int phy;
    int grund;
    // Netzmaske, Gateway, DNS (Netzwerk-Bytefolge) – Funktion 76 (W9)
    unsigned int maske;
    unsigned int gateway;
    unsigned int dns;
    unsigned char mac[6];
} esp32os_wlan_zustand_t;

static unsigned char sta_mac[6];
static int sta_mac_da;

static int zustand_innen(esp32os_wlan_zustand_t *z) {
    if (verbindet && !verbunden && esp_timer_get_time() - verbindet_seit > VERBINDET_MAX_US) {
        ESP_LOGW(TAG, "Verbindungsaufbau ohne Ergebnis nach %d s – abgebrochen", VERBINDET_MAX_US / 1000000);
        verbindet = 0;
        if (letzter_grund == GRUND_KEINE_ADRESSE) {
            // noch angemeldet: abmelden, damit der nächste Versuch von vorn
            // beginnt; der Grund bleibt
            eigene_trennung_zeit = esp_timer_get_time();
            eigene_trennung = 1;
            esp_wifi_disconnect();
        }
    }
    z->bereit = gestartet;
    z->verbindet = verbindet;
    z->verbunden = verbunden;
    z->grund = letzter_grund;
    // MAC einmal beim C6 abfragen (ändert sich nicht)
    if (gestartet && !sta_mac_da && esp_wifi_get_mac(WIFI_IF_STA, sta_mac) == ESP_OK) sta_mac_da = 1;
    memcpy(z->mac, sta_mac, 6);
    if (!verbunden) return 0;
    // Signal höchstens alle 3 s beim C6 abfragen
    int64_t jetzt = esp_timer_get_time();
    if (ap_zeit == 0 || jetzt - ap_zeit > esp32os_signal_alter) {
        // Antwortet der Funkteil drei Abfragen lang nicht (je 5 s), hängt er,
        // auch wenn der Bus noch geht
        static int stumm;
        wifi_ap_record_t ap;
        esp_err_t r = esp_wifi_sta_get_ap_info(&ap);
        stumm = r == ESP_OK || esp_timer_get_time() - jetzt < 4000000 ? 0 : stumm + 1;
        if (stumm >= 3) {
            stumm = 0;
            ausgefallen = 1;
        }
        if (r == ESP_OK) {
            ap_rssi = ap.rssi;
            ap_kanal = ap.primary;
            // Ausgehandelter Modus (nicht nur, was der Zugangspunkt kann)
            // Bit 7: Modus ausgehandelt (sonst: was der Zugangspunkt kann)
            wifi_phy_mode_t m;
            if (version_geprueft && phymode_geht && esp_wifi_sta_get_negotiated_phymode(&m) == ESP_OK) {
                ap_phy = 0x80 | (m == WIFI_PHY_MODE_HE20 ? 8 : (m == WIFI_PHY_MODE_HT20 || m == WIFI_PHY_MODE_HT40) ? 4 : m == WIFI_PHY_MODE_11G ? 2 : 1);
            } else {
                phymode_geht = 0;
                ap_phy = (ap.phy_11b ? 1 : 0) | (ap.phy_11g ? 2 : 0) | (ap.phy_11n ? 4 : 0) | (ap.phy_11ax ? 8 : 0);
            }
            ap_zeit = jetzt;
        }
    }
    z->rssi = ap_rssi;
    z->kanal = ap_kanal;
    z->phy = ap_phy;
    esp_netif_ip_info_t ip;
    if (netz && esp_netif_get_ip_info(netz, &ip) == ESP_OK) {
        z->ip = ip.ip.addr;
        z->maske = ip.netmask.addr;
        z->gateway = ip.gw.addr;
    }
    esp_netif_dns_info_t dns;
    if (netz && esp_netif_get_dns_info(netz, ESP_NETIF_DNS_MAIN, &dns) == ESP_OK) z->dns = dns.ip.u_addr.ip4.addr;
    return 0;
}

int esp32os_wlan_zustand(esp32os_wlan_zustand_t *z) {
    memset(z, 0, sizeof *z);
    if (!auftrag_beginnen()) return 0; // startet gerade neu: nicht bereit
    int r = zustand_innen(z);
    auftrag_fertig();
    return r;
}

// Ein gefundenes Netz.
typedef struct {
    char ssid[33];
    int rssi;
    int kanal;
    int sicherheit; // wifi_auth_mode_t
    int ax;         // 802.11ax (Wi-Fi 6)
} esp32os_wlan_netz_t;

static int suchen_innen(esp32os_wlan_netz_t *liste, int max) {
    wifi_scan_config_t s;
    memset(&s, 0, sizeof s);
    // Netze ohne Namen mitnehmen: kern::wlan versucht dann die bekannten, eines
    // davon kann versteckt sein (die Liste zeigt sie nicht)
    s.show_hidden = true;
    esp_err_t r = esp_wifi_scan_start(&s, true);
    if (r != ESP_OK) {
        // Funkteil gerade beschäftigt (z. B. Verbindungsaufbau): einmal nachfassen
        vTaskDelay(pdMS_TO_TICKS(1000));
        r = esp_wifi_scan_start(&s, true);
    }
    if (r != ESP_OK) return -r;
    uint16_t n = (uint16_t)max;
    wifi_ap_record_t *aps = calloc(n ? n : 1, sizeof *aps);
    if (!aps) return -ESP_ERR_NO_MEM;
    r = esp_wifi_scan_get_ap_records(&n, aps);
    if (r != ESP_OK) {
        free(aps);
        return -r;
    }
    for (int i = 0; i < n; i++) {
        memset(&liste[i], 0, sizeof liste[i]);
        memcpy(liste[i].ssid, aps[i].ssid, 32);
        liste[i].rssi = aps[i].rssi;
        liste[i].kanal = aps[i].primary;
        liste[i].sicherheit = aps[i].authmode;
        liste[i].ax = aps[i].phy_11ax;
    }
    free(aps);
    return n;
}

// Netze suchen (blockiert ~2–3 s). Liefert die Anzahl (≤ max) oder −Fehler.
int esp32os_wlan_suchen(esp32os_wlan_netz_t *liste, int max) {
    if (!auftrag_beginnen()) return -ESP_ERR_WIFI_NOT_STARTED;
    int n = suchen_innen(liste, max);
    auftrag_fertig();
    return n;
}

// ---- Internetzeit (W3b): SNTP über lwIP; die Systemuhr stellt SNTP selbst,
// Rust erfährt den Abgleich über esp32os_ntp_gestellt().
static volatile int ntp_neu;
static int ntp_laeuft;

static void ntp_abgleich(struct timeval *tv) {
    (void)tv;
    ntp_neu = 1;
}

int esp32os_ntp_start(void) {
    if (ntp_laeuft) return 0;
    esp_sntp_config_t c = ESP_NETIF_SNTP_DEFAULT_CONFIG("pool.ntp.org");
    c.sync_cb = ntp_abgleich;
    esp_err_t r = esp_netif_sntp_init(&c);
    if (r == ESP_OK) ntp_laeuft = 1;
    return r;
}

void esp32os_ntp_stopp(void) {
    if (!ntp_laeuft) return;
    esp_netif_sntp_deinit();
    ntp_laeuft = 0;
}

// 1 = seit der letzten Abfrage neu gestellt.
int esp32os_ntp_gestellt(void) {
    int r = ntp_neu;
    ntp_neu = 0;
    return r;
}

// ---- Stromsparen (W5): bei dunklem Bildschirm iTWT mit dem Zugangspunkt
// vereinbaren (Wi-Fi 6: der C6 wacht nur zu verabredeten Zeiten auf),
// beim Aufwachen wieder abbauen. Werte wie im ESP-IDF-Beispiel: Intervall
// 512 · 2^10 µs ≈ 0,5 s, Wachdauer 255 · 256 µs ≈ 65 ms. Ergebnis kommt als
// Ereignis (siehe oben). Rückgabe: Fehlercode des Auftrags.
static esp_err_t sparen_innen(int an) {
    if (!verbunden) return ESP_ERR_WIFI_NOT_CONNECT;
    if (an) {
        wifi_itwt_setup_config_t c;
        memset(&c, 0, sizeof c);
        c.setup_cmd = TWT_REQUEST;
        c.trigger = 1;
        c.flow_type = 0;
        c.flow_id = 0;
        c.wake_invl_expn = 10;
        c.wake_duration_unit = 0;
        c.min_wake_dura = 255;
        c.wake_invl_mant = 512;
        c.twt_id = 0;
        c.timeout_time_ms = 5000;
        return esp_wifi_sta_itwt_setup(&c);
    }
    if (itwt_status != 1) return ESP_OK;
    return esp_wifi_sta_itwt_teardown(FLOW_ID_ALL);
}

int esp32os_wlan_sparen(int an) {
    if (!auftrag_beginnen()) return ESP_ERR_WIFI_NOT_STARTED;
    esp_err_t r = sparen_innen(an);
    auftrag_fertig();
    return r;
}

int esp32os_wlan_itwt_status(void) {
    return itwt_status;
}
