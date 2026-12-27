//! WLAN-Liste (W3) für die Einstellungen und die Ersteinrichtung: Zustand
//! und Knöpfe oben, darunter die gefundenen Netze (Signal, Name, Sicherheit,
//! gemerkt), zum Rollen mit dem Finger; im Stil „KolibriOS“ zum Blättern.
//! Tippen auf ein Netz verbindet: gemerkte Netze sofort, sonst nach dem
//! Passwort-Dialog (Bildschirmtastatur). Nimmt der Router das Passwort nicht
//! an, kommt der Dialog (wieder). Beim Verbinden bleibt die Seite bedienbar.
//! Nach Erfolg wird das Netz gemerkt (W4); „×“ vergisst es nach einer
//! Rückfrage. Darunter die gemerkten Netze, die gerade nicht zu finden sind,
//! und „Anderes Netz“ für versteckte (Name und Passwort von Hand). Die Knöpfe liegen ab `basis`.

use kern::ordnen::Ordnen;
use crate::ui::{self, Art, Schrift, Zeichen};
use kern::sprache::t;
use kern::sys;
use kern::wlan::{self, Netz};
use std::time::{Duration, Instant};

/// Knopf-Versätze ab `basis`; `ZEILE` und `VERGESSEN` + Index des Netzes.
pub const SUCHEN: u32 = 0;
pub const TRENNEN: u32 = 1;
pub const HOCH: u32 = 2;
pub const RUNTER: u32 = 3;
pub const ANDERES: u32 = 4;
pub const ZEILE: u32 = 1000;
pub const VERGESSEN: u32 = 2000;
/// Zeilenhöhe der Netzliste.
pub const ZEILE_H: i32 = 44;

/// Zeichen zur Signalstärke.
pub fn zeichen(rssi: i32) -> Zeichen {
    match wlan::balken(rssi) {
        0 => Zeichen::Wlan0,
        1 => Zeichen::Wlan1,
        2 => Zeichen::Wlan2,
        _ => Zeichen::Wlan3,
    }
}

/// Ein Verbindungsauftrag, dessen Ergebnis noch aussteht ([`nachsehen`]).
#[derive(Clone)]
struct Versuch {
    netz: Netz,
    /// Eben getippt; `None` = das gemerkte Passwort.
    getippt: Option<String>,
    seit: Instant,
}

/// Zustand der Liste in einem Programm.
#[derive(Default, Clone)]
pub struct Liste {
    pub netze: Vec<Netz>,
    /// Erste sichtbare Zeile (Blättern, nur im Stil „KolibriOS“).
    pub erste: usize,
    pub meldung: String,
    /// Meldung ist ein Erfolg (grün statt rot).
    pub meldung_ok: bool,
    /// Mindestens einmal gesucht.
    pub gesucht: bool,
    /// Z95: laufende Suche (`suchen`, `suche_abholen`).
    pub suche: Option<u32>,
    /// Die letzte Suche ging nicht.
    pub gescheitert: bool,
    versuch: Option<Versuch>,
}

impl Liste {
    /// Läuft eine Suche oder ein Verbindungsaufbau? Dann oft nachsehen.
    pub fn wartet(&self) -> bool {
        self.suche.is_some() || self.versuch.is_some()
    }
}

/// Zustandszeile auf höchstens `platz` Punkten: „Verbunden“ mit so viel von
/// Adresse und Namensserver, wie ganz hineinpasst, sonst die Adresse allein
/// (Pegel, Wi-Fi 6 und alles Weitere stehen in „Netzwerk“ und in der
/// WLAN-Analyse).
fn zustand_kurz(platz: i32) -> String {
    let z = wlan::zustand();
    if !z.verbunden {
        return zustand_text().replace("...", "…");
    }
    let punkte = |a: [u8; 4]| format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]);
    let ip = if z.ip == [0; 4] { String::new() } else { punkte(z.ip) };
    let dns = if z.dns == [0; 4] { String::new() } else { format!("DNS {}", punkte(z.dns)) };
    so_viel_passt(t("Connected", "Verbunden"), &[ip, dns], |s| kern::glatt::breite(Schrift::Klein, s) <= platz)
}

/// `kopf` und dahinter, mit Komma getrennt, die Teile, solange alles passt.
/// Passt nicht einmal der erste dazu, steht er allein da: `kopf` sagt auch die
/// Zeile des Netzes darunter.
fn so_viel_passt(kopf: &str, teile: &[String], passt: impl Fn(&str) -> bool) -> String {
    let mut s = kopf.to_string();
    for teil in teile.iter().filter(|t| !t.is_empty()) {
        let mehr = format!("{s}, {teil}");
        if !passt(&mehr) {
            if s == kopf && passt(teil) {
                s.clone_from(teil);
            }
            break;
        }
        s = mehr;
    }
    s
}

/// Zustandszeile im Stil „KolibriOS“: alles, auch der Pegel.
pub fn zustand_text() -> String {
    if !wlan::vorhanden() {
        return wlan::start_text().to_string();
    }
    let z = wlan::zustand();
    if z.verbunden {
        let ip = z.ip;
        let d = z.dns;
        // Namensserver mit anzeigen: hilft, wenn Seiten nicht laden (24.11.)
        let dns = if d == [0; 4] { "-".to_string() } else { format!("{}.{}.{}.{}", d[0], d[1], d[2], d[3]) };
        format!("{}.{}.{}.{}, DNS {dns}, {} dBm{}", ip[0], ip[1], ip[2], ip[3], z.rssi, if z.he { ", Wi-Fi 6" } else { "" })
    } else if z.verbindet {
        t("Connecting...", "Verbinde...").to_string()
    } else if !z.bereit {
        t("Wi-Fi is starting...", "WLAN startet...").to_string()
    } else {
        t("Not connected", "Nicht verbunden").to_string()
    }
}

/// Höhe des Kopfs über der Liste.
pub const KOPF: i32 = 58;

/// Gemerkte Netze, die die letzte Suche nicht fand: nicht in Reichweite oder
/// versteckt. Sie stehen unter den gefundenen (verbinden, vergessen).
fn nicht_gefunden(li: &Liste) -> Vec<String> {
    let mut b = wlan::bekannte();
    // vor dem ersten Ergebnis weiss es noch niemand
    if li.netze.is_empty() && (!li.gesucht || li.suche.is_some() || li.gescheitert) {
        b.clear();
    }
    b.retain(|s| li.netze.iter().all(|n| n.ssid != *s));
    b
}

/// Netz, von dem nur der Name bekannt ist (Kanal 0).
fn nur_name(ssid: String) -> Netz {
    Netz { ssid, rssi: 0, kanal: 0, sicherheit: wlan::Sicherheit::Wpa2, ax: false }
}

/// Zeile `i` der Liste.
fn netz_nr(li: &Liste, i: u32) -> Option<Netz> {
    let i = i as usize;
    li.netze.get(i).cloned().or_else(|| nicht_gefunden(li).into_iter().nth(i - li.netze.len()).map(nur_name))
}

/// Platz über den Zeilen, wenn die Suche nichts fand oder noch läuft.
fn leer_hoehe(li: &Liste) -> i32 {
    if li.netze.is_empty() && wlan::vorhanden() { 3 * ZEILE_H } else { 0 }
}

/// Höhe von Kopf und allen Zeilen, mit „Anderes Netz“ (das gibt es nur mit
/// WLAN: Ohne rollte eine leere Seite).
pub fn hoehe(li: &Liste) -> i32 {
    KOPF + leer_hoehe(li) + (li.netze.len() + nicht_gefunden(li).len() + usize::from(wlan::vorhanden())) as i32 * ZEILE_H
}

/// Seite ab (x, y) in der Breite w zeichnen: oben Zustand und Knöpfe, darunter
/// die Netze, soweit sie in `teil` liegen; Knöpfe ab `basis`. Im Stil
/// „KolibriOS“ `zeilen` Netze ab `erste`.
pub fn zeichnen(li: &Liste, (x, y, w): (i32, i32, i32), teil: &ui::Teil, zeilen: usize, basis: u32) {
    if kern::thema::oldschool() {
        return crate::alt::seiten::wlan_liste(li, y, zeilen, basis);
    }
    let f = ui::farben();
    let z = wlan::zustand();
    let mit = wlan::verbunden_mit();
    let b = 112;
    let trennen = z.verbunden || z.verbindet;
    if teil.zeigt(y, KOPF) {
        let platz = w - (b + 8) * (1 + i32::from(trennen)) - 8;
        let stand = zustand_kurz(platz);
        sys::malen(|m| {
            let titel = mit.as_deref().map(wlan::anzeigename).unwrap_or_else(|| t("Wi-Fi", "WLAN").to_string());
            ui::z_text(m, x, y + 18, platz, Schrift::TextFett, &titel, f.text);
            ui::z_text(m, x, y + 38, platz, Schrift::Klein, &stand, if z.verbunden { f.gruen } else { f.text2 });
        });
        let knopf = |id, l, text| {
            sys::malen(|m| ui::z_knopf(m, f, l, Art::Normal, None, text));
            teil.ziel(basis + id, l);
        };
        if wlan::vorhanden() {
            knopf(SUCHEN, (x + w - b, y + 6, b, 40), t("Search", "Suchen"));
            if trennen {
                knopf(TRENNEN, (x + w - 2 * b - 8, y + 6, b, 40), t("Disconnect", "Trennen"));
            }
        }
    }
    let bekannt = wlan::bekannte();
    let ly = y + KOPF;
    let zeile = |k: usize| ly + leer_hoehe(li) + k as i32 * ZEILE_H;
    let fern = nicht_gefunden(li);
    let namen = li.netze.iter().map(|n| (&n.ssid, Some(n))).chain(fern.iter().map(|s| (s, None)));
    for (k, (ssid, n)) in namen.enumerate() {
        let zy = zeile(k);
        if !teil.zeigt(zy, ZEILE_H) {
            continue;
        }
        let ist = mit.as_deref() == Some(ssid.as_str());
        let gemerkt = bekannt.contains(ssid);
        let geht = n.is_none_or(|n| n.sicherheit.unterstuetzt());
        // gesichert zeigt das Schloss; welche Verschlüsselung es ist, sagt die
        // WLAN-Analyse
        let gesichert = n.is_some_and(|n| n.sicherheit.braucht_passwort());
        let bild = match n {
            Some(n) => zeichen(n.rssi),
            None if ist => zeichen(z.rssi),
            None => Zeichen::WlanAus,
        };
        let info = match (ist, geht, gemerkt) {
            (true, ..) => t("connected", "verbunden"),
            (_, false, _) => t("not supported", "nicht unterstützt"),
            (.., true) => t("saved", "gemerkt"),
            _ if !gesichert => t("open", "offen"),
            _ => "",
        };
        let name = wlan::anzeigename(ssid);
        let rechts = x + w - if gemerkt { 46 } else { 6 } - if gesichert { 22 } else { 0 };
        sys::malen(|m| {
            if ist {
                ui::z_schleier(m, (x - 6, zy, w + 6, ZEILE_H - 2), 12, (kern::thema::akzent(), if f.dunkel { 80 } else { 36 }));
            }
            let cy = zy + ZEILE_H / 2 - 1;
            ui::z_zeichen(m, x + 14, cy, 20, bild, if ist { kern::thema::akzent_text() } else { f.text });
            let ib = kern::glatt::breite(Schrift::Klein, info);
            ui::z_text(m, x + 34, cy, rechts - x - 44 - ib, if ist { Schrift::TextFett } else { Schrift::Text }, &name, if geht { f.text } else { f.text3 });
            ui::z_rechts(m, rechts, cy, 180, Schrift::Klein, info, f.text2);
            if gesichert {
                ui::z_zeichen(m, rechts + 14, cy - 1, 16, Zeichen::Schloss, f.text2);
            }
            if gemerkt {
                ui::z_zeichen(m, x + w - 22, cy, 16, Zeichen::Zu, f.text2);
            }
            if !ist {
                ui::z_linie(m, f, x + 34, zy + ZEILE_H - 1, w - 34);
            }
        });
        teil.ziel(basis + ZEILE + k as u32, (x - 6, zy, if gemerkt { w - 38 } else { w + 6 }, ZEILE_H - 1));
        if gemerkt {
            teil.ziel(basis + VERGESSEN + k as u32, (x + w - 44, zy, 44, ZEILE_H - 1));
        }
    }
    let zy = zeile(li.netze.len() + fern.len());
    if wlan::vorhanden() && teil.zeigt(zy, ZEILE_H) {
        // verstecktes Netz: Die Suche zeigt es nicht
        sys::malen(|m| {
            ui::z_zeichen(m, x + 14, zy + ZEILE_H / 2 - 1, 20, Zeichen::Plus, f.text2);
            ui::z_text(m, x + 34, zy + ZEILE_H / 2 - 1, w - 40, Schrift::Text, t("Other network…", "Anderes Netz…"), f.text);
        });
        teil.ziel(basis + ANDERES, (x - 6, zy, w + 6, ZEILE_H - 1));
    }
    if li.gesucht && li.netze.is_empty() && wlan::vorhanden() {
        let (was, titel, satz) = match li.suche {
            Some(_) => (Zeichen::Suche, t("Searching for networks…", "Suche Netze…"), t("This takes a few seconds.", "Das dauert einige Sekunden.")),
            None if li.gescheitert => (Zeichen::Warnung, t("The search did not work", "Die Suche hat nicht geklappt"), t("Please try again.", "Bitte nochmals suchen.")),
            None => (Zeichen::WlanAus, t("No networks found", "Keine Netze gefunden"), t("Move closer to the router and search again.", "Näher zum Router gehen und nochmals suchen.")),
        };
        ui::leerzustand((x, ly, w, leer_hoehe(li)), was, titel, satz, false);
    }
}

/// Ist das Netz-Fenster leer und zeigt selbst, was los ist? (Dann braucht es
/// keine Meldung am unteren Rand.)
fn leer_sagt_es(l: &Liste) -> bool {
    l.netze.is_empty() && !kern::thema::oldschool()
}

fn sucht_text() -> &'static str {
    t("Searching for networks...", "Suche Netze...")
}

/// Suche beginnen. Z95: Sie dauert einige Sekunden und läuft deshalb neben dem
/// Programm (`kern::wlan::suche_beginnen`) – es bleibt bedienbar und holt das
/// Ergebnis mit [`suche_abholen`].
pub fn suchen(l: &mut Liste) {
    l.gesucht = true;
    if l.suche.is_some() {
        return;
    }
    l.meldung = if leer_sagt_es(l) { String::new() } else { sucht_text().to_string() };
    l.meldung_ok = false;
    l.suche = Some(wlan::suche_beginnen());
    // (danach: Die Suche des Fensters kommt zuerst dran)
    wlan::jetzt_versuchen();
}

/// Ist die Suche fertig? Dann das Ergebnis übernehmen (`true` = neu zeichnen).
pub fn suche_abholen(l: &mut Liste) -> bool {
    let Some(r) = l.suche.and_then(wlan::suche_ergebnis) else { return false };
    l.suche = None;
    // eine Meldung, die inzwischen kam („Verbunden mit …“), bleibt stehen
    let steht_noch = l.meldung == sucht_text();
    l.gescheitert = r.is_err();
    match r {
        Ok(mut n) => {
            // gemerkte Netze zuerst, sonst nach Signal
            let bekannt = wlan::bekannte();
            n.ordnen_je(|n| !bekannt.contains(&n.ssid));
            l.netze = n;
            l.erste = 0;
            if steht_noch {
                l.meldung.clear();
            }
        }
        Err(e) if steht_noch || l.meldung.is_empty() => {
            l.meldung = if leer_sagt_es(l) { String::new() } else { mit_nummer(t("Search failed", "Suche fehlgeschlagen"), e) };
            l.meldung_ok = false;
        }
        Err(_) => {}
    }
    true
}

/// Fehlernummer des Treibers: ins Log, im Stil „KolibriOS“ wie früher auch
/// auf den Bildschirm.
pub(crate) fn mit_nummer(text: &str, e: i32) -> String {
    sys::debug_text(&format!("WLAN: {text} ({e})\n"));
    if kern::thema::oldschool() { format!("{text} ({e})") } else { text.to_string() }
}

/// So lange wartet die Seite auf eine Verbindung.
const VERBINDEN_MAX: Duration = Duration::from_secs(25);

/// Netz `n` verbinden. Das dauert einige Sekunden; die Seite bleibt solange
/// bedienbar und holt das Ergebnis mit [`nachsehen`].
fn verbinden(l: &mut Liste, n: Netz, getippt: Option<String>, neu: &mut dyn FnMut(&Liste)) {
    // vor dem Auftrag: Er wartet, bis eine laufende Suche fertig ist
    l.meldung = format!("{} {}...", t("Connecting to", "Verbinde mit"), wlan::anzeigename(&n.ssid));
    neu(l);
    let passwort = getippt.clone().or_else(|| wlan::passwort_von(&n.ssid)).unwrap_or_default();
    match wlan::verbinden(&n.ssid, &passwort, true) {
        Ok(()) => l.versuch = Some(Versuch { netz: n, getippt, seit: Instant::now() }),
        Err(e) => l.meldung = mit_nummer(t("Could not connect", "Verbinden nicht möglich"), e),
    }
}

/// Nach dem Passwort fragen, dann verbinden.
fn fragen(l: &mut Liste, n: Netz, mut frage: &str, vorgabe: &str, neu: &mut dyn FnMut(&Liste)) {
    let mut vorgabe = vorgabe.to_string();
    loop {
        let Some(p) = crate::dateimanager::passwort_dialog(&format!("{frage} {}", wlan::anzeigename(&n.ssid)), &vorgabe) else { return };
        // kürzer ist kein WLAN-Passwort; ohne geht nur, wo es niemand weiss
        if p.len() >= 8 || (p.is_empty() && n.kanal == 0) {
            return verbinden(l, n, Some(p), neu);
        }
        (frage, vorgabe) = (t("At least 8 characters for", "Mindestens 8 Zeichen für"), p);
    }
}

/// Steht das Ergebnis eines Verbindungsauftrags fest? Dann melden und, wenn
/// der Router das Passwort nicht annahm, nochmals fragen (`true` = neu
/// zeichnen).
pub fn nachsehen(l: &mut Liste, neu: &mut dyn FnMut(&Liste)) -> bool {
    let z = wlan::zustand();
    let Some(v) = l.versuch.take_if(|v| !z.verbindet || v.seit.elapsed() > VERBINDEN_MAX) else { return false };
    l.meldung_ok = z.verbunden;
    if let Some(mit) = wlan::verbunden_mit() {
        l.meldung = format!("{} {}", t("Connected to", "Verbunden mit"), wlan::anzeigename(&mit));
    } else if z.verbindet && z.grund != wlan::KEINE_ADRESSE {
        l.meldung = t("Connection timed out", "Zeitüberschreitung beim Verbinden").to_string();
    } else {
        l.meldung = gescheitert_text(&v.netz.ssid, z.grund);
        if wlan::passwort_falsch(z.grund) && v.netz.sicherheit.braucht_passwort() {
            neu(l);
            // vertippt (der Text bleibt stehen), oder der Router hat ein neues
            // Passwort. Das gemerkte kommt nicht ins Feld: „Zeigen“ verriete es
            fragen(l, v.netz, t("Wrong password?", "Falsches Passwort?"), v.getippt.as_deref().unwrap_or(""), neu);
        }
    }
    true
}

/// Warum die Verbindung mit `ssid` nicht ging. Mit dem Namen: Oben steht
/// gleich wieder „Verbunden“, sobald das Gerät ins Netz davor zurückgeht.
fn gescheitert_text(ssid: &str, grund: u16) -> String {
    let warum = Some(wlan::grund_text(grund)).filter(|g| !g.is_empty()).unwrap_or(t("Not connected", "Nicht verbunden"));
    format!("{}: {warum}", wlan::anzeigename(ssid))
}

/// Die Seite ist nicht mehr zu sehen: Die Verbindung läuft weiter (und wird
/// gemerkt), das Ergebnis meldet niemand mehr.
pub fn verlassen(l: &mut Liste) {
    if l.versuch.take().is_some() {
        l.meldung.clear();
    }
}

/// Netz angetippt: verbinden, wenn nötig nach dem Passwort-Dialog.
fn waehlen(l: &mut Liste, n: Netz, neu: &mut dyn FnMut(&Liste)) {
    let name = wlan::anzeigename(&n.ssid);
    if !n.sicherheit.unterstuetzt() {
        l.meldung = match n.sicherheit {
            art if kern::thema::oldschool() => format!("{name}: {} ({})", t("not supported", "nicht unterstützt"), art.name()),
            wlan::Sicherheit::Firma => format!("{name}: {}", t("needs a user name, that does not work here", "braucht einen Benutzernamen, das geht hier nicht")),
            wlan::Sicherheit::Wep | wlan::Sicherheit::Wpa => format!("{name}: {}", t("its encryption is outdated and unsafe", "Verschlüsselung veraltet und unsicher")),
            _ => format!("{name}: {}", t("not supported", "nicht unterstützt")),
        };
        return;
    }
    if wlan::verbunden_mit().as_deref() == Some(n.ssid.as_str()) {
        l.meldung = format!("{} {name}", t("Already connected to", "Schon verbunden mit"));
        l.meldung_ok = true;
        return;
    }
    if !n.sicherheit.braucht_passwort() || wlan::passwort_von(&n.ssid).is_some() {
        verbinden(l, n, None, neu);
    } else {
        let vorgabe = wlan::test_passwort(&n.ssid).unwrap_or_default();
        let frage = if n.kanal == 0 { t("Password (empty if open) for", "Passwort (leer, wenn offen) für") } else { t("Password for", "Passwort für") };
        fragen(l, n, frage, &vorgabe, neu);
    }
}

/// Knopf behandeln (`true` = gehörte zur Liste).
pub fn knopf_behandeln(l: &mut Liste, id: u32, basis: u32, zeilen: usize, neu: &mut dyn FnMut(&Liste)) -> bool {
    let Some(r) = id.checked_sub(basis) else { return false };
    l.meldung_ok = false;
    // (sie galt dem Netz davor und stünde nach „Abbrechen“ noch da)
    if (ZEILE..VERGESSEN).contains(&r) && l.suche.is_none() {
        l.meldung.clear();
    }
    match r {
        SUCHEN => suchen(l),
        TRENNEN => {
            l.versuch = None;
            wlan::trennen();
            l.meldung = t("Disconnected", "Getrennt").to_string();
            l.meldung_ok = true;
        }
        HOCH => l.erste = l.erste.saturating_sub(zeilen),
        RUNTER => {
            if l.erste + zeilen < l.netze.len() {
                l.erste += zeilen;
            }
        }
        ANDERES => {
            if let Some(name) = crate::dateimanager::name_dialog(t("Name of the network", "Name des Netzes"), "") {
                // doch in der Liste? Dann gilt, was die Suche weiss
                let n = l.netze.iter().find(|n| n.ssid == name).cloned().unwrap_or_else(|| nur_name(name));
                waehlen(l, n, neu);
            }
        }
        ZEILE..VERGESSEN => {
            if let Some(n) = netz_nr(l, r - ZEILE) {
                waehlen(l, n, neu);
            }
        }
        r if r >= VERGESSEN => {
            if let Some(n) = netz_nr(l, r - VERGESSEN) {
                // zurückholen lässt es sich nicht, und das × liegt neben der Zeile
                let satz = format!("{} {}", t("This deletes the saved password for", "Das löscht das gespeicherte Passwort für"), wlan::anzeigename(&n.ssid));
                if !crate::dateimanager::frage(t("Forget network", "Netz vergessen"), &satz, t("Forget", "Vergessen")) {
                    return true;
                }
                // sonst bliebe es bis zum Neustart verbunden
                let dabei = l.versuch.take_if(|v| v.netz.ssid == n.ssid).is_some() || wlan::verbunden_mit().as_ref() == Some(&n.ssid);
                let ok = if dabei { wlan::trennen_und_vergessen(&n.ssid) } else { wlan::vergessen(&n.ssid) };
                l.meldung_ok = ok;
                l.meldung = if ok {
                    format!("{}: {}", wlan::anzeigename(&n.ssid), t("forgotten", "vergessen"))
                } else {
                    crate::dateimanager::ungespeichert().to_string()
                };
            }
        }
        _ => return false,
    }
    true
}

/// Mitteilung: Die gemerkten Netze liessen sich nicht speichern (nach dem
/// Merken bzw. Vergessen eines Netzes). Platz schafft, andere zu vergessen.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn nicht_gesichert(gemerkt: bool) {
    let text = if gemerkt {
        t("Network not saved: storage is full", "Netz nicht gemerkt: Speicher voll")
    } else {
        t("Password not deleted: storage is full", "Passwort nicht gelöscht: Speicher voll")
    };
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{text}\" -W >einstellungen wifi"));
}

/// Der Funkteil lässt sich nicht mehr starten (Meldung der Firmware).
pub fn ausgefallen() {
    let text = t("Wi-Fi does not respond. Restart the device to use it again.", "Das WLAN antwortet nicht. Starte das Gerät neu, dann geht es wieder.");
    let _ = kern::datei::starten("/sys/@notify", &format!("\"{text}\" -W >einstellungen wifi"));
}

#[cfg(test)]
mod tests {
    /// Ohne WLAN steht nur der Kopf da: nichts zu rollen.
    #[test]
    fn ohne_wlan_nichts_zu_rollen() {
        assert!(!super::wlan::vorhanden());
        assert_eq!(super::hoehe(&super::Liste::default()), super::KOPF);
    }

    /// Das Gerät geht danach zurück ins Netz davor: „Verbunden“ steht dann
    /// oben, und unten nicht das Gegenteil.
    #[test]
    fn gescheitert_nennt_das_netz() {
        assert_eq!(super::gescheitert_text("Heimnetz", 15), "Heimnetz: Wrong password?");
        assert_eq!(super::gescheitert_text("Heimnetz", 0), "Heimnetz: Not connected");
    }

    #[test]
    fn zustandszeile_nimmt_nur_ganze_teile() {
        let teile = ["192.168.1.161".to_string(), "DNS 192.168.1.1".to_string()];
        let auf = |n: usize| super::so_viel_passt("Verbunden", &teile, |t| t.len() <= n);
        assert_eq!(auf(60), "Verbunden, 192.168.1.161, DNS 192.168.1.1");
        assert_eq!(auf(30), "Verbunden, 192.168.1.161");
        assert_eq!(auf(15), "192.168.1.161");
        assert_eq!(auf(10), "Verbunden");
    }
}
