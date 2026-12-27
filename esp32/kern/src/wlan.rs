//! WLAN des Kerns (Block D). Die Firmware meldet ihren Treiber (ESP32-C6 über
//! esp_hosted) mit [`treiber_setzen`] an; am PC gibt es die [`Simulation`]
//! für die Tests. Programme (Einstellungen, Taskleiste, später die
//! Netzwerk-Systemfunktionen) fragen nur hier.
//!
//! * Zustand: [`wache`] (Firmware-Faden, alle 0,5 s) liest ihn beim Treiber
//!   und legt ihn ab; [`zustand`] ist dadurch billig (Taskleiste).
//! * Bekannte Netze (W4): zuletzt benutztes zuerst, höchstens
//!   [`MAX_BEKANNT`]; gespeichert im Treiber (Board: NVS).
//! * Automatisch verbinden: [`wache`] versucht, wenn nicht verbunden, zuerst
//!   das zuletzt benutzte Netz; gelingt das nicht, sucht es nach
//!   bekannten Netzen und verbindet mit dem stärksten (Pause wächst bis
//!   [`PAUSE_MAX_MS`]; [`jetzt_versuchen`] kürzt sie ab). „Trennen“ von Hand
//!   hält das an, bis wieder verbunden wird.
//!
//! Passwörter erscheinen nie im Log.
//!
//! Speicher: Programme rufen hier aus ihrem Faden auf; ihr Heap verschwindet
//! beim Programmende. Darum entsteht alles, was im Kern bleibt (Zustand,
//! bekannte Netze, Aufträge an den Treiber), im
//! [`kern_abschnitt`](crate::kern_abschnitt), und Kopien für das Programm
//! entstehen außerhalb davon (im Heap des Programms). Gesperrt wird immer im
//! Kern-Abschnitt (am Board legt das erste Sperren ein pthread-Objekt an).

use crate::ordnen::Ordnen;
use std::sync::{Mutex, OnceLock};

/// Zustand der Verbindung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zustand {
    /// Treiber läuft (Transport zum Koprozessor steht).
    pub bereit: bool,
    /// Verbindungsaufbau läuft.
    pub verbindet: bool,
    /// Verbunden und IP-Adresse erhalten.
    pub verbunden: bool,
    pub ip: [u8; 4],
    /// Signal in dBm (nur verbunden).
    pub rssi: i32,
    pub kanal: u8,
    /// 802.11ax (HE) ausgehandelt.
    pub he: bool,
    /// Grund der letzten Trennung (`wifi_err_reason_t`), 0 = keiner.
    pub grund: u16,
    /// Netzmaske, Gateway, DNS-Server (Funktion 76).
    pub maske: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    /// MAC-Adresse der Station (Funktion 76.0).
    pub mac: [u8; 6],
}

/// Sicherheit eines Netzes (`wifi_auth_mode_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sicherheit {
    Offen,
    Wep,
    Wpa,
    Wpa2,
    Wpa3,
    Wpa2Wpa3,
    Firma,
    Andere,
}

impl Sicherheit {
    pub fn aus_authmode(m: i32) -> Sicherheit {
        match m {
            0 | 9 => Sicherheit::Offen, // offen, OWE (verschlüsselt ohne Passwort)
            1 => Sicherheit::Wep,
            2 => Sicherheit::Wpa,
            3 | 4 => Sicherheit::Wpa2,
            6 => Sicherheit::Wpa3,
            7 => Sicherheit::Wpa2Wpa3,
            5 | 10 | 12 | 13 => Sicherheit::Firma,
            _ => Sicherheit::Andere,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Sicherheit::Offen => crate::sprache::t("open", "offen"),
            Sicherheit::Wep => "WEP",
            Sicherheit::Wpa => "WPA",
            Sicherheit::Wpa2 => "WPA2",
            Sicherheit::Wpa3 => "WPA3",
            Sicherheit::Wpa2Wpa3 => "WPA2/WPA3",
            Sicherheit::Firma => "Enterprise",
            Sicherheit::Andere => "?",
        }
    }

    pub fn braucht_passwort(self) -> bool {
        self != Sicherheit::Offen
    }

    /// Verbindbar: offen oder WPA2/WPA3 mit Passwort. WEP und WPA (ohne 2)
    /// gelten als unsicher und werden abgelehnt (Schwelle WPA2 im Treiber),
    /// Enterprise braucht Zertifikate/Benutzer (nicht vorgesehen).
    pub fn unterstuetzt(self) -> bool {
        matches!(self, Sicherheit::Offen | Sicherheit::Wpa2 | Sicherheit::Wpa3 | Sicherheit::Wpa2Wpa3)
    }
}

/// Ein gefundenes Netz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Netz {
    pub ssid: String,
    pub rssi: i32,
    pub kanal: u8,
    pub sicherheit: Sicherheit,
    /// Zugangspunkt kann 802.11ax.
    pub ax: bool,
}

/// Z88: Bis dahin (`zeit::nanos`, in 0,1 s) soll das Signal frisch sein.
static SCHNELL_BIS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Das Signal in den nächsten zwei Sekunden öfter abfragen (WLAN-Karte).
pub fn signal_schnell() {
    SCHNELL_BIS.store((crate::zeit::nanos() / 100_000_000) as u32 + 20, core::sync::atomic::Ordering::Relaxed);
}

/// Für den Treiber: höchstens so alt (ms) darf [`Zustand::rssi`] sein.
pub fn signal_alter_ms() -> u32 {
    if ((crate::zeit::nanos() / 100_000_000) as u32) < SCHNELL_BIS.load(core::sync::atomic::Ordering::Relaxed) { 350 } else { 3000 }
}

/// Signalstärke in Balken 0..=4.
pub fn balken(rssi: i32) -> u8 {
    match rssi {
        r if r >= -55 => 4,
        r if r >= -67 => 3,
        r if r >= -75 => 2,
        r if r >= -85 => 1,
        _ => 0,
    }
}

/// Trennungsgründe, hinter denen meist ein falsches Passwort steckt.
pub fn passwort_falsch(g: u16) -> bool {
    matches!(g, 2 | 15 | 202 | 204)
}

/// Eigener Grund (wlan.c): Das Passwort stimmte, aber der Router vergibt
/// keine Adresse. Steht schon da, solange noch auf sie gewartet wird.
pub const KEINE_ADRESSE: u16 = 1000;

/// Text zum Trennungsgrund (`wifi_err_reason_t`).
pub fn grund_text(g: u16) -> &'static str {
    use crate::sprache::t;
    match g {
        0 => "",
        _ if passwort_falsch(g) => t("Wrong password?", "Falsches Passwort?"),
        201 => t("Network not found", "Netz nicht gefunden"),
        203 | 205 => t("Connection failed", "Verbindung fehlgeschlagen"),
        210 | 211 => t("Security not supported", "Sicherheit nicht unterstützt"),
        8 => t("Disconnected", "Getrennt"),
        KEINE_ADRESSE => t("The router gives no address", "Der Router vergibt keine Adresse"),
        _ => t("Connection lost", "Verbindung verloren"),
    }
}

/// Treiber der Plattform (Board: ESP32-C6, PC: [`Simulation`]).
pub trait Treiber: Send + Sync {
    /// Aktueller Zustand (Board: kann den Koprozessor fragen, nur aus [`wache`]).
    fn zustand(&self) -> Zustand;
    /// Netze suchen (blockiert einige Sekunden).
    fn suchen(&self) -> Result<Vec<Netz>, i32>;
    /// Verbindungsauftrag; das Ergebnis zeigt [`Treiber::zustand`].
    fn verbinden(&self, ssid: &str, passwort: &str) -> Result<(), i32>;
    fn trennen(&self);
    /// Gespeicherte bekannte Netze (SSID, Passwort).
    fn laden(&self) -> Vec<(String, String)>;
    fn sichern(&self, netze: &[(String, String)]) -> bool;
    /// Entwicklung (Autopilot `!wlan …`): `kaputt` = der Funkteil fällt aus,
    /// `wach`/`sparsam` = schläft zwischen den Paketen nie/kurz.
    fn test(&self, _was: &str) {}
}

/// Längste Pause zwischen zwei Versuchen: Kommt der Router nach einem Neustart
/// wieder, soll das Gerät bald verbunden sein (vorher bis 5 min).
const PAUSE_MAX_MS: u64 = 60_000;
/// Pause, wenn sich die bekannten Netze nicht sichern liessen.
const SICHERN_PAUSE_MS: u64 = 60_000;

/// Höchstzahl bekannter Netze.
pub const MAX_BEKANNT: usize = 8;

static TREIBER: OnceLock<Box<dyn Treiber>> = OnceLock::new();

#[derive(Default)]
struct Lage {
    zustand: Zustand,
    /// Bekannte Netze, zuletzt benutztes zuerst (`None` = noch nicht geladen).
    bekannt: Option<Vec<(String, String)>>,
    /// „Trennen“ von Hand: nicht automatisch verbinden.
    von_hand_getrennt: bool,
    /// Nach erfolgreicher Verbindung merken (SSID, Passwort).
    merken_nach: Option<(String, String)>,
    /// Netz des letzten Verbindungsauftrags.
    ziel: Option<String>,
    /// Bekannte Netze geändert, noch nicht gesichert: Gesichert wird nur in
    /// [`wache`] (Firmware-Faden). Am Board darf Flash nur aus einem Task
    /// mit internem Stapel geschrieben werden; Programme haben PSRAM-Stapel.
    sichern_noetig: bool,
    /// Vorher nicht wieder versuchen (der letzte Versuch scheiterte).
    sichern_ab_ms: u64,
    /// Das Scheitern ist gemeldet.
    sichern_gemeldet: bool,
    /// Letzte Änderung: gemerkt (sonst vergessen).
    gemerkt: bool,
    /// Zähler der Verbindungsaufträge (automatischer Versuch erkennt, dass
    /// inzwischen von Hand verbunden wurde).
    auftrag: u32,
    naechster_versuch_ms: u64,
    pause_ms: u64,
    versuche: u32,
    /// Seit der letzten Verbindung schon ohne Suche versucht.
    direkt_versucht: bool,
    /// Letzte Abfrage beim Treiber.
    abgefragt_ms: Option<u64>,
    /// Testnetz aus `wlan.local` (nur Test-Builds): (SSID, Passwort).
    test: Option<(String, String)>,
    /// Test-Builds: SSIDs in der Anzeige durch „Netz N“ ersetzt.
    anonym: Vec<String>,
}

static LAGE: Mutex<Option<Lage>> = Mutex::new(None);
/// Suchen und Verbinden nacheinander (der Koprozessor kann nur eines).
static BETRIEB: Mutex<()> = Mutex::new(());

/// Ändern: `f` läuft im Kern-Abschnitt (Belegungen im System-Heap).
fn mit_lage<R>(f: impl FnOnce(&mut Lage) -> R) -> R {
    crate::kern_abschnitt(|| {
        let mut g = LAGE.lock().unwrap_or_else(|e| e.into_inner());
        f(g.get_or_insert_with(Lage::default))
    })
}

/// Lesen: im Kern-Abschnitt sperren, `f` (Kopien) im Heap des Aufrufers.
fn lesen<R>(f: impl FnOnce(&Lage) -> R) -> R {
    let mut g = crate::kern_abschnitt(|| {
        let mut g = LAGE.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(Lage::default);
        g
    });
    f(g.get_or_insert_with(Lage::default))
}

fn treiber() -> Option<&'static dyn Treiber> {
    TREIBER.get().map(|b| b.as_ref())
}

/// Treiber anmelden (einmal beim Start der Firmware).
pub fn treiber_setzen(t: Box<dyn Treiber>) -> bool {
    mit_lage(|_| ());
    crate::kern_abschnitt(|| TREIBER.set(t).is_ok())
}

/// Test-Builds (`bauen_flashen.ps1 -Wlan`): Testnetz aus `wlan.local`.
/// Die Anzeige zeigt dann keine echten SSIDs ([`anzeigename`]; Fotos für
/// die Nachweise), das Testnetz steht in der Liste oben, und der
/// Passwort-Dialog ist damit vorbelegt ([`test_passwort`]).
pub fn test_netz_setzen(ssid: &str, passwort: &str) {
    mit_lage(|l| l.test = Some((ssid.to_string(), passwort.to_string())));
}

/// Name für die Anzeige (Test-Builds: anonymisiert).
pub fn anzeigename(ssid: &str) -> String {
    // None = echter Name, Some(None) = Testnetz, Some(Some(i)) = „Netz i+1“
    let art = mit_lage(|l| match &l.test {
        None => None,
        Some((t, _)) if t == ssid => Some(None),
        Some(_) => Some(Some(match l.anonym.iter().position(|x| x == ssid) {
            Some(i) => i,
            None => {
                l.anonym.push(ssid.to_string());
                l.anonym.len() - 1
            }
        })),
    });
    match art {
        None => ssid.to_string(),
        Some(None) => crate::sprache::t("Test network (wlan.local)", "Testnetz (wlan.local)").to_string(),
        Some(Some(i)) => format!("{} {}", crate::sprache::t("Network", "Netz"), i + 1),
    }
}

/// Passwort-Vorgabe für das Testnetz (nur Test-Builds).
pub fn test_passwort(ssid: &str) -> Option<String> {
    lesen(|l| l.test.as_ref().filter(|(t, _)| t == ssid).map(|(_, p)| p.clone()))
}

/// Siehe [`Treiber::test`].
pub fn test(was: &str) {
    if let Some(t) = treiber() {
        t.test(was);
    }
}

/// Gibt es WLAN?
pub fn vorhanden() -> bool {
    treiber().is_some()
}

/// Solange kein Treiber da ist: 0 = dieses Gerät hat kein WLAN (PC), 1 = es
/// startet, 2 = der Start ist gescheitert.
static START: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// Meldung der Firmware: Das WLAN startet bzw. startete nicht.
pub fn start_melden(gescheitert: bool) {
    START.store(1 + u8::from(gescheitert), core::sync::atomic::Ordering::Relaxed);
}

/// Zustand, solange [`vorhanden`] nicht gilt.
pub fn start_text() -> &'static str {
    use crate::sprache::t;
    match START.load(core::sync::atomic::Ordering::Relaxed) {
        0 => t("Wi-Fi not available", "WLAN nicht verfügbar"),
        1 => t("Wi-Fi is starting...", "WLAN startet..."),
        _ => t("Wi-Fi did not start. Restart the device.", "WLAN startet nicht. Gerät neu starten."),
    }
}

/// Zuletzt bekannter Zustand (billig, ohne Koprozessor).
pub fn zustand() -> Zustand {
    if treiber().is_none() {
        return Zustand::default();
    }
    mit_lage(|l| l.zustand)
}

/// SSID des verbundenen Netzes.
pub fn verbunden_mit() -> Option<String> {
    if treiber().is_none() {
        return None;
    }
    lesen(|l| if l.zustand.verbunden { l.ziel.clone() } else { None })
}

/// Netze suchen, nach Signal sortiert, jede SSID einmal (stärkster Punkt).
/// Läuft gerade ein Verbindungsaufbau, wird erst dessen Ende abgewartet
/// (höchstens 15 s) – der Funkteil lehnt eine Suche währenddessen ab.
fn suchen_innen() -> Result<Vec<Netz>, i32> {
    Ok(zusammenfassen(suchen_roh()?))
}

/// Je Name das stärkste, ohne die versteckten; starke zuerst.
fn zusammenfassen(mut n: Vec<Netz>) -> Vec<Netz> {
    n.retain(|x| !x.ssid.is_empty());
    n.ordnen_nach(|a, b| b.rssi.cmp(&a.rssi));
    let mut gesehen: Vec<String> = Vec::new();
    n.retain(|x| {
        if gesehen.contains(&x.ssid) {
            false
        } else {
            gesehen.push(x.ssid.clone());
            true
        }
    });
    // Test-Builds: Testnetz oben (Autopilot tippt die erste Zeile)
    if let Some(t) = lesen(|l| l.test.as_ref().map(|(s, _)| s.clone()))
        && let Some(i) = n.iter().position(|x| x.ssid == t)
    {
        let x = n.remove(i);
        n.insert(0, x);
    }
    n
}

/// Mit einem Netz verbinden; nach Erfolg wird es gemerkt (`merken`).
fn verbinden_innen(ssid: &str, passwort: &str, merken: bool) -> Result<(), i32> {
    let t = treiber().ok_or(-1)?;
    // Erst BETRIEB, dann der neue Zustand, dann der Treiber: [`wache`] liest
    // den Treiber nur unter BETRIEB und kann so keinen veralteten Zustand
    // (noch das alte Netz verbunden) über den neuen Auftrag schreiben.
    let _b = crate::kern_abschnitt(|| BETRIEB.lock().unwrap_or_else(|e| e.into_inner()));
    mit_lage(|l| {
        l.von_hand_getrennt = false;
        l.auftrag = l.auftrag.wrapping_add(1);
        l.ziel = Some(ssid.to_string());
        l.merken_nach = merken.then(|| (ssid.to_string(), passwort.to_string()));
        l.zustand.verbindet = true;
        l.zustand.verbunden = false;
        l.zustand.grund = 0;
    });
    // Treiber im Kern-Abschnitt: was er sich merkt, gehört dem Kern
    let r = crate::kern_abschnitt(|| t.verbinden(ssid, passwort));
    if r.is_err() {
        mit_lage(|l| {
            l.zustand.verbindet = false;
            l.merken_nach = None;
        });
    }
    r
}

/// Trennen (von Hand: kein automatisches Wiederverbinden bis zum nächsten
/// [`verbinden`]).
fn trennen_innen() {
    if let Some(t) = treiber() {
        mit_lage(|l| {
            l.von_hand_getrennt = true;
            l.merken_nach = None;
        });
        crate::kern_abschnitt(|| t.trennen());
        mit_lage(|l| {
            l.zustand.verbunden = false;
            l.zustand.verbindet = false;
        });
    }
}

fn bekannt_laden(l: &mut Lage) -> &mut Vec<(String, String)> {
    if l.bekannt.is_none() {
        let mut v = treiber().map(|t| t.laden()).unwrap_or_default();
        v.truncate(MAX_BEKANNT);
        l.bekannt = Some(v);
    }
    l.bekannt.get_or_insert_with(Vec::new)
}

/// SSIDs der bekannten Netze (zuletzt benutztes zuerst).
pub fn bekannte() -> Vec<String> {
    mit_lage(|l| {
        bekannt_laden(l);
    });
    lesen(|l| l.bekannt.iter().flatten().map(|(s, _)| s.clone()).collect())
}

/// Passwort eines bekannten Netzes (zum Wiederverbinden aus der Liste).
pub fn passwort_von(ssid: &str) -> Option<String> {
    mit_lage(|l| {
        bekannt_laden(l);
    });
    lesen(|l| l.bekannt.iter().flatten().find(|(s, _)| s == ssid).map(|(_, p)| p.clone()))
}

/// Netz merken bzw. nach vorne holen (gesichert beim nächsten [`wache`]).
pub fn merken(ssid: &str, passwort: &str) -> bool {
    treiber().is_some()
        && mit_lage(|l| {
            let b = bekannt_laden(l);
            // Schon vorne mit gleichem Passwort: nichts schreiben (Flash
            // schonen; jedes automatische Wiederverbinden landet hier)
            if b.first().is_some_and(|(s, p)| s == ssid && p == passwort) {
                return true;
            }
            b.retain(|(x, _)| x != ssid);
            b.insert(0, (ssid.to_string(), passwort.to_string()));
            b.truncate(MAX_BEKANNT);
            geaendert(l, true);
            true
        })
}

/// Bekanntes Netz vergessen (gesichert beim nächsten [`wache`]).
pub fn vergessen(ssid: &str) -> bool {
    treiber().is_some()
        && mit_lage(|l| {
            let b = bekannt_laden(l);
            let vorher = b.len();
            b.retain(|(x, _)| x != ssid);
            if b.len() != vorher {
                geaendert(l, false);
            }
            // auch nicht wieder merken, wenn es gerade verbindet
            l.merken_nach.take_if(|m| m.0 == ssid);
            true
        })
}

/// Die Liste hat sich geändert: beim nächsten [`wache`] sichern.
fn geaendert(l: &mut Lage, gemerkt: bool) {
    (l.sichern_noetig, l.sichern_ab_ms, l.sichern_gemeldet, l.gemerkt) = (true, 0, false, gemerkt);
}

/// Geänderte bekannte Netze sichern (aus [`wache`], Firmware-Faden). Geht es
/// nicht, erst nach [`SICHERN_PAUSE_MS`] wieder: Jeder Versuch nutzt den Flash
/// ab. Meldet je Änderung nur das erste Scheitern.
fn sichern_falls_noetig(t: &dyn Treiber, jetzt_ms: u64) -> Option<Ereignis> {
    mit_lage(|l| {
        if !l.sichern_noetig || jetzt_ms < l.sichern_ab_ms {
            return None;
        }
        let liste = bekannt_laden(l).clone();
        l.sichern_noetig = !t.sichern(&liste);
        if !l.sichern_noetig {
            return None;
        }
        l.sichern_ab_ms = jetzt_ms + SICHERN_PAUSE_MS;
        (!core::mem::replace(&mut l.sichern_gemeldet, true)).then_some(Ereignis::NichtGesichert { gemerkt: l.gemerkt })
    })
}

/// Die Pause bis zum nächsten automatischen Versuch abkürzen (Bildschirm wieder
/// an, WLAN-Seite geöffnet): [`wache`] versucht es beim nächsten Durchgang.
pub fn jetzt_versuchen() {
    mit_lage(|l| (l.pause_ms, l.naechster_versuch_ms) = (0, 0));
}

/// Was [`wache`] getan hat (für das Log der Firmware).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ereignis {
    Verbunden { ip: [u8; 4], rssi: i32, kanal: u8, he: bool },
    Getrennt { grund: u16 },
    /// Automatischer Versuch mit dem bekannten Netz Nr. `nr` (Liste, 0 = zuletzt benutzt).
    Versuch { nr: usize },
    KeinBekanntesNetz,
    /// Die bekannten Netze liessen sich nicht sichern (Speicher voll), nachdem
    /// eines gemerkt bzw. vergessen wurde.
    NichtGesichert { gemerkt: bool },
}

/// Zustand alle 0,5 s nachführen und automatisch verbinden (Firmware-Faden).
/// `jetzt_ms`: monotone Zeit. Gibt aus, was sich getan hat.
pub fn wache(jetzt_ms: u64) -> Vec<Ereignis> {
    let mut ereignisse = Vec::new();
    let Some(t) = treiber() else { return ereignisse };
    // Treiber lesen und übernehmen unter BETRIEB (siehe `verbinden`)
    let betrieb = crate::kern_abschnitt(|| BETRIEB.lock().unwrap_or_else(|e| e.into_inner()));
    let neu = crate::kern_abschnitt(|| t.zustand());
    let (alt, merken_nach) = mit_lage(|l| {
        let alt = l.zustand;
        l.zustand = neu;
        l.abgefragt_ms = Some(jetzt_ms);
        let m = if neu.verbunden { l.merken_nach.take() } else { None };
        if !neu.verbunden && !neu.verbindet && alt.verbindet {
            // Versuch gescheitert: nicht merken, und nicht sofort den
            // nächsten beginnen – das Fenster sähe das Ergebnis nie
            l.merken_nach = None;
            l.naechster_versuch_ms = l.naechster_versuch_ms.max(jetzt_ms + 1000);
        }
        if neu.verbunden {
            // reisst sie ab, gleich wieder versuchen
            (l.pause_ms, l.naechster_versuch_ms, l.versuche) = (0, 0, 0);
            l.direkt_versucht = false;
        }
        (alt, m)
    });
    drop(betrieb);
    if neu.verbunden && !alt.verbunden {
        ereignisse.push(Ereignis::Verbunden { ip: neu.ip, rssi: neu.rssi, kanal: neu.kanal, he: neu.he });
    }
    if !neu.verbunden && alt.verbunden {
        ereignisse.push(Ereignis::Getrennt { grund: neu.grund });
    }
    if let Some((s, p)) = merken_nach {
        merken(&s, &p);
    }
    ereignisse.extend(sichern_falls_noetig(t, jetzt_ms));
    if neu.verbunden || neu.verbindet || !neu.bereit {
        return ereignisse;
    }
    // Nicht verbunden: bekannte Netze probieren?
    let bereit = mit_lage(|l| !l.von_hand_getrennt && jetzt_ms >= l.naechster_versuch_ms && !bekannt_laden(l).is_empty());
    if !bereit {
        return ereignisse;
    }
    let (liste, auftrag_vorher, direkt) = mit_lage(|l| (bekannt_laden(l).clone(), l.auftrag, !core::mem::replace(&mut l.direkt_versucht, true)));
    // Zuerst ohne eigene Suche mit dem zuletzt benutzten Netz: Der Treiber sucht
    // beim Verbinden selbst, nach dem Einschalten steht das WLAN 2,6 s früher.
    // Geht es nicht, folgt gleich der Weg mit Suche.
    if direkt && let Some((ssid, passwort)) = liste.first() {
        if verbinden(ssid, passwort, true).is_ok() {
            ereignisse.push(Ereignis::Versuch { nr: 0 });
        }
        return ereignisse;
    }
    let gefunden = suchen_alle().unwrap_or_default();
    // Während der Suche (einige Sekunden) von Hand verbunden oder getrennt?
    // Dann nicht dazwischenfunken.
    let still = mit_lage(|l| l.auftrag != auftrag_vorher || l.von_hand_getrennt || l.zustand.verbindet || l.zustand.verbunden);
    if still {
        return ereignisse;
    }
    // Bekannte Netze in Reichweite, stärkstes zuerst
    let mut kandidaten: Vec<(usize, i32)> = liste
        .iter()
        .enumerate()
        .filter_map(|(i, (s, _))| gefunden.iter().filter(|n| n.ssid == *s).map(|n| n.rssi).max().map(|r| (i, r)))
        .collect();
    // Ein verstecktes Netz (ohne Namen) kann eines der bekannten sein: Nur ein
    // Versuch zeigt es
    if kandidaten.is_empty() && gefunden.iter().any(|n| n.ssid.is_empty()) {
        kandidaten = (0..liste.len()).map(|i| (i, 0)).collect();
    }
    kandidaten.ordnen_nach(|a, b| b.1.cmp(&a.1));
    let versuche = mit_lage(|l| {
        l.pause_ms = (l.pause_ms * 2).clamp(15_000, PAUSE_MAX_MS);
        l.naechster_versuch_ms = jetzt_ms + l.pause_ms;
        l.versuche += 1;
        l.versuche
    });
    if kandidaten.is_empty() {
        ereignisse.push(Ereignis::KeinBekanntesNetz);
        return ereignisse;
    }
    // Bei wiederholtem Scheitern reihum die nächsten Kandidaten
    let nr = kandidaten[(versuche as usize - 1) % kandidaten.len()].0;
    let (s, p) = &liste[nr];
    if verbinden(s, p, true).is_ok() {
        ereignisse.push(Ereignis::Versuch { nr });
    }
    ereignisse
}

/// Simulierter Treiber (PC-Tests, Desktop am PC): feste Netzliste,
/// Verbinden gelingt mit dem richtigen Passwort beim nächsten [`wache`].
pub struct Simulation {
    netze: Vec<(Netz, String)>,
    innen: Mutex<SimInnen>,
    /// So lange braucht eine Suche (am Gerät einige Sekunden).
    suchdauer: std::time::Duration,
}

#[derive(Default)]
struct SimInnen {
    verbunden: Option<String>,
    /// Verbindungsauftrag: (SSID, Passwort richtig?).
    auftrag: Option<(String, bool)>,
    grund: u16,
    /// Verstecktes Netz in Reichweite: (Name, Passwort).
    versteckt: Option<(String, String)>,
    gespeichert: Vec<(String, String)>,
    /// Sichern geht nicht.
    voll: bool,
    suchen_zahl: u32,
    sichern_zahl: u32,
}

impl Simulation {
    /// `netze`: (Netz, Passwort).
    pub fn neu(netze: Vec<(Netz, String)>) -> Simulation {
        Simulation { netze, innen: Mutex::new(SimInnen::default()), suchdauer: std::time::Duration::ZERO }
    }

    /// Z95: mit einer Suche, die dauert wie am Gerät.
    pub fn mit_suchdauer(self, suchdauer: std::time::Duration) -> Simulation {
        Simulation { suchdauer, ..self }
    }

    /// Mit gespeicherten bekannten Netzen (wie nach einem Neustart).
    pub fn mit_gespeicherten(self, g: Vec<(String, String)>) -> Simulation {
        self.innen.lock().unwrap_or_else(|e| e.into_inner()).gespeichert = g;
        self
    }

    /// Ab jetzt ist ein verstecktes Netz in Reichweite: Die Suche findet es
    /// ohne Namen.
    pub fn verstecken(&self, ssid: &str, passwort: &str) {
        self.sperre().versteckt = Some((ssid.into(), passwort.into()));
    }

    /// Speicher voll: Sichern scheitert.
    pub fn voll(&self, voll: bool) {
        self.sperre().voll = voll;
    }

    /// Das Netz mit diesem Namen und sein Passwort.
    fn finden(&self, i: &SimInnen, ssid: &str) -> Option<(Netz, String)> {
        let v = i.versteckt.iter().filter(|v| v.0 == ssid).map(|v| (Self::ohne_namen(), v.1.clone()));
        self.netze.iter().filter(|(n, _)| n.ssid == ssid).cloned().chain(v).next()
    }

    fn ohne_namen() -> Netz {
        Netz { ssid: String::new(), rssi: -55, kanal: 11, sicherheit: Sicherheit::Wpa2, ax: false }
    }

    /// Netz verschwindet (Zugangspunkt aus): Verbindung trennen.
    pub fn abbrechen(&self, grund: u16) {
        let mut i = self.innen.lock().unwrap_or_else(|e| e.into_inner());
        i.verbunden = None;
        i.grund = grund;
    }

    fn sperre(&self) -> std::sync::MutexGuard<'_, SimInnen> {
        crate::kern_abschnitt(|| self.innen.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Anzahl Suchläufe (Tests).
    pub fn suchen_zahl(&self) -> u32 {
        self.sperre().suchen_zahl
    }

    /// Anzahl Schreibvorgänge der bekannten Netze (Tests).
    pub fn sichern_zahl(&self) -> u32 {
        self.sperre().sichern_zahl
    }
}

impl Treiber for Simulation {
    fn zustand(&self) -> Zustand {
        let mut i = self.sperre();
        if let Some((s, ok)) = i.auftrag.take() {
            if ok {
                i.verbunden = Some(s);
                i.grund = 0;
            } else {
                i.verbunden = None;
                i.grund = if self.finden(&i, &s).is_some() { 15 } else { 201 };
            }
            // Auftrag erledigt; „verbindet“ endet hier
        }
        let netz = i.verbunden.as_ref().and_then(|s| self.finden(&i, s));
        let netz = netz.as_ref();
        Zustand {
            bereit: true,
            verbindet: false,
            verbunden: netz.is_some(),
            ip: if netz.is_some() { [192, 168, 1, 50] } else { [0; 4] },
            rssi: netz.map_or(0, |(n, _)| n.rssi),
            kanal: netz.map_or(0, |(n, _)| n.kanal),
            he: netz.is_some_and(|(n, _)| n.ax),
            grund: i.grund,
            maske: if netz.is_some() { [255, 255, 255, 0] } else { [0; 4] },
            gateway: if netz.is_some() { [192, 168, 1, 1] } else { [0; 4] },
            dns: if netz.is_some() { [192, 168, 1, 1] } else { [0; 4] },
            mac: [0x02, 0, 0, 0x45, 0x53, 0x50],
        }
    }

    fn suchen(&self) -> Result<Vec<Netz>, i32> {
        self.sperre().suchen_zahl += 1;
        std::thread::sleep(self.suchdauer);
        let versteckt = self.sperre().versteckt.is_some().then(Self::ohne_namen);
        Ok(self.netze.iter().map(|(n, _)| n.clone()).chain(versteckt).collect())
    }

    fn verbinden(&self, ssid: &str, passwort: &str) -> Result<(), i32> {
        let mut i = self.sperre();
        let ok = self.finden(&i, ssid).is_some_and(|(n, p)| !n.sicherheit.braucht_passwort() || p == passwort);
        i.verbunden = None;
        i.auftrag = Some((ssid.to_string(), ok));
        Ok(())
    }

    fn trennen(&self) {
        let mut i = self.sperre();
        i.verbunden = None;
        i.auftrag = None;
        i.grund = 8;
    }

    fn laden(&self) -> Vec<(String, String)> {
        self.sperre().gespeichert.clone()
    }

    fn sichern(&self, netze: &[(String, String)]) -> bool {
        let mut i = self.sperre();
        i.sichern_zahl += 1;
        if !i.voll {
            i.gespeichert = netze.to_vec();
        }
        !i.voll
    }
}

/// Alle Funde des Funkteils, ungefiltert (auch versteckte Netze und jeder
/// Zugangspunkt einzeln) – für die WLAN-Analyse (Z45).
fn suchen_roh() -> Result<Vec<Netz>, i32> {
    let t = treiber().ok_or(-1)?;
    let start = std::time::Instant::now();
    while zustand().verbindet && start.elapsed() < std::time::Duration::from_secs(15) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _b = crate::kern_abschnitt(|| BETRIEB.lock().unwrap_or_else(|e| e.into_inner()));
    let mut n = t.suchen()?;
    // Bei schwachem Empfang überhört eine Suche selbst das eigene Netz (am
    // Guition gesehen): „Keine Netze gefunden“ wäre dann falsch
    if let Some(ssid) = verbunden_mit()
        && !n.iter().any(|x| x.ssid == ssid)
    {
        let z = zustand();
        let sicherheit = if passwort_von(&ssid).is_some_and(|p| !p.is_empty()) { Sicherheit::Wpa2 } else { Sicherheit::Offen };
        n.push(Netz { ssid, rssi: z.rssi, kanal: z.kanal, sicherheit, ax: z.he });
    }
    Ok(n)
}

// ---- Öffentliche Einstiege: geschützt (Zwangsbeenden, A6)

/// [`suchen_roh`] im geschützten Abschnitt: alle Funde, nicht nach Namen
/// zusammengefasst (Z45 WLAN-Analyse).
pub fn suchen_alle() -> Result<Vec<Netz>, i32> {
    crate::geschuetzt(|| suchen_roh())
}

/// Suche im Hintergrund: Nummer der laufenden oder letzten, läuft sie noch,
/// und was sie fand.
struct Hintergrund {
    nr: u32,
    laeuft: bool,
    fund: Option<Result<Vec<Netz>, i32>>,
}

static HINTERGRUND: Mutex<Hintergrund> = Mutex::new(Hintergrund { nr: 0, laeuft: false, fund: None });

/// Z95: Suche beginnen, ohne zu warten; das Ergebnis holt [`suche_ergebnis`]
/// mit der gelieferten Nummer. Sie läuft in einem Faden des Systems, nicht des
/// Programms: Schliesst man es mitten darin, ist sein Speicher sofort frei
/// (Einstellungen: 6 MB – der Browser fände sonst keinen Platz).
pub fn suche_beginnen() -> u32 {
    let sperren = || HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner());
    let arbeit = move || {
        let r = suchen_roh();
        let mut h = sperren();
        (h.laeuft, h.fund) = (false, Some(r));
    };
    crate::kern_abschnitt(|| {
        let mut h = sperren();
        if h.laeuft {
            return h.nr;
        }
        (h.nr, h.laeuft, h.fund) = (h.nr.wrapping_add(1).max(1), true, None);
        let nr = h.nr;
        drop(h);
        if !crate::prozess::hilfsfaden(c"wlansuche", 8 * 1024, arbeit) {
            // kein Platz für den Faden: hier suchen
            arbeit();
        }
        nr
    })
}

/// Ergebnis der Suche `nr` im Heap des Aufrufers; None = läuft noch. Eine
/// inzwischen von anderer Seite begonnene Suche liefert dasselbe.
pub fn suche_ergebnis(nr: u32) -> Option<Result<Vec<Netz>, i32>> {
    suche_ergebnis_alle(nr).map(|r| r.map(zusammenfassen))
}

/// Dasselbe mit allen Funden wie [`suchen_alle`].
pub fn suche_ergebnis_alle(nr: u32) -> Option<Result<Vec<Netz>, i32>> {
    let fund = crate::kern_abschnitt(|| {
        let h = HINTERGRUND.lock().unwrap_or_else(|e| e.into_inner());
        if h.laeuft || nr == 0 { None } else { h.fund.clone() }
    });
    fund.map(crate::prozess::ins_programm)
}

/// [`suchen_innen`] im geschützten Abschnitt (`BETRIEB` und Treiber).
pub fn suchen() -> Result<Vec<Netz>, i32> {
    crate::geschuetzt(|| suchen_innen())
}

/// [`verbinden_innen`] im geschützten Abschnitt (`BETRIEB` und Treiber).
pub fn verbinden(ssid: &str, passwort: &str, merken: bool) -> Result<(), i32> {
    crate::geschuetzt(|| verbinden_innen(ssid, passwort, merken))
}

/// [`trennen_innen`] im geschützten Abschnitt (`BETRIEB` und Treiber).
/// Das Netz `ssid` vergessen, mit dem wir verbunden sind (oder es gerade
/// werden): trennen, löschen, und dann gleich nach einem der anderen sehen.
/// Liefert, ob es gelöscht ist.
pub fn trennen_und_vergessen(ssid: &str) -> bool {
    // (bis es aus der Liste ist, verbände [`wache`] sonst gleich wieder)
    trennen();
    let ok = vergessen(ssid);
    mit_lage(|l| (l.von_hand_getrennt, l.pause_ms, l.naechster_versuch_ms) = (false, 0, 0));
    ok
}

pub fn trennen() {
    crate::geschuetzt(|| trennen_innen())
}

/// Darf der Funkteil zwischen zwei Baken schlafen? Wach antwortet er sofort,
/// mit Pausen spart er Strom, und jedes Paket wartet. Darum nur bei dunklem
/// Bildschirm, und auch dann nicht, solange viel ankommt (Radio, Dateien).
#[derive(Default)]
pub struct Pausen {
    /// None: noch nicht eingestellt
    stand: Option<bool>,
    beschaeftigt_ms: u64,
}

impl Pausen {
    /// So viele Pakete seit der letzten Frage (etwa 0,5 s) sind viel: Ein
    /// Radiosender braucht 6, sonst kommt ab und zu eines.
    const VIEL: i32 = 5;
    const RUHIG_MS: u64 = 10_000;

    /// Seit der letzten Frage kamen `pakete` an. Some: So ist er jetzt
    /// einzustellen (auch nach jedem Verbinden einmal).
    pub fn neu(&mut self, jetzt_ms: u64, dunkel: bool, verbunden: bool, pakete: i32) -> Option<bool> {
        if !dunkel || pakete >= Self::VIEL {
            self.beschaeftigt_ms = jetzt_ms;
        }
        let soll = verbunden.then(|| dunkel && jetzt_ms.saturating_sub(self.beschaeftigt_ms) >= Self::RUHIG_MS);
        if core::mem::replace(&mut self.stand, soll) == soll { None } else { soll }
    }

    pub fn an(&self) -> bool {
        self.stand == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::Pausen;

    #[test]
    fn pausen_nur_wenn_es_dunkel_und_ruhig_ist() {
        let mut p = Pausen::default();
        assert_eq!(p.neu(0, false, false, 0), None);
        assert_eq!(p.neu(500, false, true, 3), Some(false));
        assert_eq!(p.neu(1000, false, true, 90), None);
        // dunkel: erst nach einer Weile
        assert_eq!(p.neu(1500, true, true, 3), None);
        assert_eq!(p.neu(10_900, true, true, 3), None);
        assert_eq!(p.neu(11_000, true, true, 3), Some(true));
        assert!(p.an());
        // es kommt etwas: gleich wieder wach, und danach wieder Pausen
        assert_eq!(p.neu(11_500, true, true, 40), Some(false));
        assert_eq!(p.neu(21_000, true, true, 0), None);
        assert_eq!(p.neu(21_500, true, true, 0), Some(true));
        // Verbindung weg und wieder da: neu einstellen
        assert_eq!(p.neu(22_000, true, false, 0), None);
        assert_eq!(p.neu(22_500, true, true, 0), Some(true));
        assert_eq!(p.neu(23_000, false, true, 0), Some(false));
    }
}
