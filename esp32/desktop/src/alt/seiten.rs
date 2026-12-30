//! Einstellungen im Stil „KolibriOS“: Startseite mit zwölf weissen Kacheln,
//! Seiten mit Zurück-Knopf und den Knöpfen von früher. Die Kennungen sind die
//! der übrigen Stile (`einstellungen`), so bleiben deren Ereignisse gleich.
//! „Personalisieren“ (Kachel mit dem Bild) zeichnet `einstellungen` selbst.

use super::{breit, feld, knopf, rechteck, text, wahl};
use crate::einstellungen::*;
use crate::konfig::{self, Design};
use crate::shell::{LEISTE_H, NAME, VERSION, bild_auf, symbol};
use core::sync::atomic::Ordering::Relaxed;
use kern::sprache::{Sprache, aktuell, t};
use kern::{sys, wlan, zeit};

/// Kacheln der Startseite: (Seite, englisch, deutsch, Symbol). Die letzte
/// startet gleich die Ortssuche des Wetters.
pub const KACHELN: [(Option<Seite>, &str, &str, usize); 12] = [
    (Some(Seite::Anzeige), "Display", "Anzeige", 7),
    (Some(Seite::Ton), "Sound", "Ton", 64),
    (Some(Seite::Akku), "Battery", "Akku", 121),
    (Some(Seite::Zeit), "Date & time", "Datum & Zeit", 52),
    (Some(Seite::Touch), "Touch", "Touch", 54),
    (Some(Seite::Stil), "Personalise", "Aussehen", 46),
    (Some(Seite::Speicher), "Storage", "Speicher", 50),
    (Some(Seite::Sprache), "Language", "Sprache", 69),
    (Some(Seite::Energie), "Power", "Energie", 119),
    (Some(Seite::Wlan), "Wi-Fi", "WLAN", 33),
    (Some(Seite::System), "System", "System", 113),
    (None, "Weather", "Wetter-Ort", 128),
];

/// Kachelgrösse und -lage (Arbeitsbereich 630 × 259, 6 × 2).
const KW: i32 = 98;
const KH: i32 = 117;

/// Höhe des Kopfs einer Seite (Zurück-Knopf und Name).
pub const KOPF: i32 = 54;

const DUNKEL: u32 = 0x202020;

/// Symbol zur Seite (Treffer der Suche).
pub fn symbol_von(s: Seite) -> usize {
    KACHELN.iter().find(|k| k.0 == Some(s)).map_or(5, |k| k.3)
}

/// Zurück-Knopf und Name der Seite.
pub(crate) fn kopf(s: Seite) {
    wahl(seiten_knopf(Seite::Start), (8, 6, 56, 42), false, "<");
    if let Some(k) = KACHELN.iter().find(|k| k.0 == Some(s)) {
        text(76, 19, t(k.1, k.2), 0x1A3A6A);
    }
}

/// Startseite.
fn start() {
    for (i, (s, en, de, sym)) in KACHELN.iter().enumerate() {
        let i = i as i32;
        let (x, y) = (6 + i % 6 * (KW + 6), 8 + i / 6 * (KH + 8));
        feld(s.map_or(WETTER_ORT, seiten_knopf), (x, y, KW, KH), 0xFFFFFF);
        bild_auf(&symbol(*sym, 48), x + (KW - 48) / 2, y + 16, |_, _| 0);
        let name = t(en, de);
        text(x + (KW - breit(name)) / 2, y + 78, name, DUNKEL);
    }
}

/// Lage der Felder des Reglers (Finger zieht darin).
pub const REGLER: crate::ui::Lage = (100, 104, 400, 32);

/// Helligkeit bzw. Lautstärke: − und + mit Feldern dazwischen.
fn regler(wert: u8, min: u8, max: u8) {
    let y = 96;
    wahl(MINUS, (20, y, 64, 48), false, "-");
    let n = i32::from(max - min) + 1;
    let bw = 400 / n;
    for i in 0..n {
        rechteck((100 + i * bw, y + 8, bw - 4, 32), if i <= i32::from(wert - min) { kern::thema::akzent() } else { 0xC8C8C8 });
    }
    wahl(PLUS, (100 + n * bw + 16, y, 64, 48), false, "+");
    text(100, y + 56, &format!("{wert} / {max}"), 0x303030);
}

/// Höhe des Arbeitsbereichs.
fn hoehe() -> i32 {
    kern::fenster::hoehe() - LEISTE_H - sys::stil(4, 0, 0, &mut []).0 as i32 - 5
}

/// Eine Seite ausser „Personalisieren“ (Fenster und Grund stehen schon).
pub(crate) fn zeichnen(z: &Zustand) {
    if z.seite != Seite::Start {
        kopf(z.seite);
    }
    match z.seite {
        Seite::Start => start(),
        Seite::Stil => {}
        Seite::Anzeige => anzeige(),
        Seite::Ton => {
            text(20, 70, t("Volume (a test tone plays on change)", "Lautstärke (Probeton beim Ändern)"), DUNKEL);
            regler(konfig::LAUTSTAERKE.load(Relaxed), 0, 10);
        }
        Seite::Akku => match konfig::AKKU.load(Relaxed) {
            255 => {
                text(20, 70, t("Battery level: not measurable", "Akkustand: nicht messbar"), DUNKEL);
                text(20, 100, t("This board charges the battery but does", "Diese Platine lädt den Akku, misst die"), 0x505050);
                text(20, 120, t("not measure its voltage.", "Spannung aber nicht."), 0x505050);
            }
            p => {
                text(20, 70, &format!("{}: {p} %", t("Battery level", "Akkustand")), DUNKEL);
                rechteck((20, 100, 400, 40), 0xC8C8C8);
                rechteck((20, 100, (4 * i32::from(p)).max(1), 40), if p < 20 { 0xC03030 } else { 0x3A9A4A });
            }
        },
        Seite::Zeit => uhrzeit(&z.zeit),
        Seite::Touch => {
            let tp = sys::eingabe::touchpad();
            wahl(TOUCHPAD, (20, 66, 420, 48), tp, if tp { t("Touchpad mode: on", "Touchpad-Modus: an") } else { t("Touchpad mode: off", "Touchpad-Modus: aus") });
            // der Knopf schaltet auf das andere Layout
            let (id, l) = match crate::tastatur::layout() {
                crate::tastatur::Layout::Ch => (LAYOUT + 1, t("Keyboard layout: Swiss German (CH)", "Tastaturlayout: Schweizerdeutsch (CH)")),
                crate::tastatur::Layout::Us => (LAYOUT, t("Keyboard layout: US", "Tastaturlayout: US")),
            };
            wahl(id, (20, 126, 420, 48), false, l);
            text(20, 190, t("Touchpad mode: finger moves a pointer, tap = click.", "Touchpad-Modus: Finger bewegt einen Zeiger, Tippen = Klick."), 0x505050);
        }
        Seite::Speicher => speicher(z),
        Seite::Energie => energie(z.meldung.is_empty()),
        Seite::Wlan => wlan_liste(&z.wlan, 0, WLAN_ZEILEN, WLAN),
        Seite::System => {
            text(20, 64, &format!("{NAME} {VERSION}"), DUNKEL);
            text(20, 88, t("Updates come from the GitHub release (HTTPS, checksum checked).", "Updates kommen vom GitHub-Release (HTTPS, Prüfsumme geprüft)."), 0x606060);
            let geht = kern::aktualisierung::vorhanden();
            let l = (20, 116, 300, 48);
            let s = t("Check for updates", "Nach Updates suchen");
            if geht { wahl(UPDATE_SUCHEN, l, false, s) } else { knopf(UPDATE_SUCHEN, l, 0xE8E8E8, s, 0x909090) }
            if let Some(f) = &z.update {
                let text = if z.update_fertig { t("Restart now", "Jetzt neu starten").to_string() } else if z.update_laedt.is_some() { t("Cancel", "Abbrechen").to_string() } else { format!("{} {}", t("Install", "Installieren:"), f.version) };
                wahl(UPDATE_INSTALLIEREN, (330, 116, 290, 48), true, &text);
            }
            if z.update_text.is_empty() && !geht {
                text(20, 172, t("Updates need Wi-Fi.", "Updates brauchen WLAN."), 0x808080);
            }
            text(20, 172, &z.update_text, 0x1A3A6A);
            wahl(
                BROWSER,
                (20, 188, 190, 42),
                konfig::BROWSER_NAECHSTER_START.load(Relaxed),
                if konfig::BROWSER_NAECHSTER_START.load(Relaxed) {
                    t("Browser: on", "Browser: an")
                } else {
                    t("Browser: off", "Browser: aus")
                },
            );
            #[cfg(feature = "esphome-ota")]
            wahl(
                OTA_PASSWORD,
                (220, 188, 190, 42),
                konfig::ota_password().ok().flatten().is_some(),
                if konfig::ota_password().ok().flatten().is_some() {
                    t("OTA password: set", "OTA-Passwort: gesetzt")
                } else {
                    t("OTA password: off", "OTA-Passwort: aus")
                },
            );
            wahl(WERKSZUSTAND, (420, 188, 200, 42), false, t("Erase this device", "Gerät zurücksetzen"));
        }
        Seite::Sprache => {
            for (i, (name, s)) in [("English", Sprache::Englisch), ("Deutsch", Sprache::Deutsch)].iter().enumerate() {
                wahl(SPRACHE + i as u32, (20 + i as i32 * 220, 70, 200, 48), aktuell() == *s, name);
            }
        }
    }
    let (meldung, gut) = if z.seite == Seite::Wlan && z.meldung.is_empty() {
        (&z.wlan.meldung, z.wlan.meldung_ok || z.wlan.meldung.ends_with("..."))
    } else {
        (&z.meldung, z.meldung_gut)
    };
    if !meldung.is_empty() {
        text(8, hoehe() - 20, &super::kuerzen(meldung, 77), if gut { 0x1A5A9A } else { 0xB03030 });
    }
}

fn anzeige() {
    text(20, 70, t("Brightness", "Helligkeit"), DUNKEL);
    regler(konfig::HELLIGKEIT.load(Relaxed), 1, 10);
    let an = konfig::GEDREHT.load(Relaxed);
    wahl(DREHEN, (20, 172, 420, 40), an, if an { t("Rotate screen 180 degrees: on", "Bildschirm um 180 Grad drehen: an") } else { t("Rotate screen 180 degrees: off", "Bildschirm um 180 Grad drehen: aus") });
    // aus, an, automatisch nach der Uhrzeit: jeder Tipp einen Schritt weiter
    let d = konfig::design();
    let s = match d {
        Design::Hell => t("Dark: off", "Dunkel: aus"),
        Design::Dunkel => t("Dark: on", "Dunkel: an"),
        Design::Auto => t("Dark: automatic", "Dunkel: automat."),
    };
    wahl(DESIGN + (d as u32 + 1) % 3, (450, 172, 160, 40), d != Design::Hell, s);
    text(20, 228, "Widgets:", DUNKEL);
    let bits = crate::widgets::AN.load(Relaxed);
    for (platz, (i, k)) in crate::widgets::angeboten().enumerate() {
        wahl(WIDGET + i as u32, (110 + platz as i32 * 128, 218, 120, 36), bits & k.bit() != 0, k.name());
    }
}

fn uhrzeit(w: &[i64; FELDER]) {
    let namen = [t("Day", "Tag"), t("Month", "Monat"), t("Year", "Jahr"), t("Hour", "Stunde"), t("Minute", "Minute")];
    for (i, n) in namen.iter().enumerate() {
        let x = 10 + i as i32 * 120;
        text(x + (100 - breit(n)) / 2, 58, n, 0x404040);
        wahl(FELD_PLUS + i as u32, (x, 78, 100, 42), false, "+");
        let v = if i == 2 { format!("{}", w[i]) } else { format!("{:02}", w[i]) };
        // Wert in einem weissen Feld mit Rahmen
        super::kasten((x, 123, 100, 25), 0xA8A8A8, 0xFFFFFF);
        text(x + (100 - breit(&v)) / 2, 127, &v, 0x101010);
        wahl(FELD_MINUS + i as u32, (x, 150, 100, 42), false, "-");
    }
    wahl(UEBERNEHMEN, (10, 204, 220, 44), true, t("Set clock", "Uhr stellen"));
    let j = ortszeit_felder();
    let s = format!("{}: {:02}.{:02}.{} {:02}:{:02}", t("Now", "Jetzt"), j[0], j[1], j[2], j[3], j[4]);
    text(368 - breit(&s), 19, &s, 0x404040);
    // (so breit, dass der Name der Vorgabe ganz hineinpasst)
    wahl(ZONE, (380, 10, 240, 34), false, crate::zonen::ZONEN[crate::zonen::gewaehlt()].name());
    // Internetzeit (W3b): ein/aus, letzter Abgleich
    let an = zeit::ntp_an();
    let status = match (an, zeit::ntp_gestellt_um()) {
        (false, _) => t("Internet time: off", "Internetzeit: aus").to_string(),
        (true, Some(u)) => {
            let l = zeit::lokal(u).rem_euclid(86_400);
            format!("{} {:02}:{:02}", t("Internet time: set", "Internetzeit: gestellt"), l / 3600, l / 60 % 60)
        }
        (true, None) if wlan::zustand().verbunden => t("Internet time: on, waiting", "Internetzeit: an, wartet").to_string(),
        (true, None) => t("Internet time: on (needs Wi-Fi)", "Internetzeit: an (braucht WLAN)").to_string(),
    };
    wahl(NTP, (246, 204, 374, 44), an, &status);
}

fn speicher(z: &Zustand) {
    let karte = crate::sicherung::karte_da();
    for (i, (pfad, name)) in [("/sd0/1", t("SD card", "SD-Karte")), ("/rd/1", t("Internal", "Intern"))].iter().enumerate() {
        let y = 56 + i as i32 * 46;
        text(20, y, name, DUNKEL);
        match platz_text(pfad) {
            Some((s, belegt)) => {
                rechteck((20, y + 20, 500, 16), 0xC8E0C8);
                rechteck((20, y + 20, (belegt / 2).max(1), 16), kern::thema::akzent());
                text(520 - breit(&s), y, &s, 0x404040);
            }
            None => text(20, y + 20, if i == 0 && !karte { t("none found (FAT32 only)", "keine gefunden (nur FAT32)") } else { t("not available", "nicht verfügbar") }, 0x808080),
        }
    }
    let ftp = crate::ftp::ENABLED.load(Relaxed);
    let ftp_address = crate::dateiserver::eigene_adresse()
        .map_or_else(
            || t("FTP: Wi-Fi needed", "FTP: WLAN nötig").to_string(),
            |address| if ftp {
                format!("FTP: {address}:21")
            } else {
                t("FTP: off", "FTP: aus").to_string()
            },
        );
    wahl(FTP, (20, 142, 500, 34), ftp, &ftp_address);
    // Z78: Sicherung auf die SD-Karte
    text(20, 184, t("Backup on the SD card (settings, appointments, notes, saved games)", "Sicherung auf der SD-Karte (Einstellungen, Termine, Notizen, Spielstände)"), DUNKEL);
    let i = crate::sicherung::info();
    let s = match &i {
        _ if !karte => t("Insert an SD card (FAT32) and open this page again to back up.", "Zum Sichern eine SD-Karte (FAT32) einlegen und diese Seite neu öffnen.").to_string(),
        Some(i) => sicherung_text(i),
        None => t("No backup yet. Wi-Fi password and PIN are not included.", "Noch keine Sicherung. WLAN-Passwort und PIN sind nie dabei.").to_string(),
    };
    text(20, 204, &s, 0x606060);
    let l = |i: i32| (10 + i * 206, 224, 200, 34);
    if karte {
        wahl(SICHERN, l(0), false, t("Back up now", "Jetzt sichern"));
    } else {
        knopf(SICHERN, l(0), 0xE8E8E8, t("Back up now", "Jetzt sichern"), 0x909090);
    }
    if z.zurueck_frage.is_some() {
        knopf(ZURUECKHOLEN, l(1), 0xB03030, t("Tap again to restore", "Nochmals tippen"), 0xFFFFFF);
    } else if i.is_some() {
        wahl(ZURUECKHOLEN, l(1), false, t("Restore...", "Zurückholen..."));
    } else {
        knopf(ZURUECKHOLEN, l(1), 0xE8E8E8, t("Restore...", "Zurückholen..."), 0x909090);
    }
    let an = crate::sicherung::AUTOMATISCH.load(Relaxed);
    wahl(AUTO_SICHERN, l(2), an, if an { t("Automatic: on", "Automatisch: an") } else { t("Automatic: off", "Automatisch: aus") });
}

/// Energie (Z67): drei Zeilen mit Zeiten, darunter Always-on, PIN, Sperren.
/// `frei`: Die Zeile für Meldungen ist frei.
fn energie(frei: bool) {
    use crate::sperre::{ALWAYS_ON as AOD, FOTOS, MODUS, SPERRE_AN, SPERREN_NACH};
    let m = MODUS.load(Relaxed);
    let sperre = m & SPERRE_AN != 0;
    let aod = sperre && m & AOD != 0;
    let zeile = |y: i32, i: usize| (160 + i as i32 * 78, y, 74, 40);
    text(14, 70, t("Lock after:", "Sperren nach:"), DUNKEL);
    let nach = SPERREN_NACH.load(Relaxed);
    for (i, &s) in konfig::SPERREN_WAHL.iter().enumerate() {
        let an = if s == 0 { !sperre } else { sperre && nach == s };
        wahl(SPERREN + i as u32, zeile(58, i), an, &if s == 0 { t("Off", "Aus").to_string() } else { dauer(s) });
    }
    text(14, 116, if aod { t("Always-on after:", "Zeigen nach:") } else { t("Screen off after:", "Licht aus nach:") }, DUNKEL);
    for (i, &s) in konfig::AUS_WAHL.iter().enumerate() {
        wahl(AUS + i as u32, zeile(104, i), konfig::BILDSCHIRM_AUS.load(Relaxed) == s, &dauer(s));
    }
    text(14, 162, t("Sleep after:", "Ruhezustand nach:"), DUNKEL);
    if aod && frei {
        text(8, hoehe() - 20, t("The device does not sleep while always-on is on.", "Kein Ruhezustand, solange dauerhaft angezeigt wird."), DUNKEL);
    }
    let ruhe = konfig::RUHE_NACH.load(Relaxed);
    for (i, &s) in konfig::RUHE_WAHL.iter().enumerate() {
        if aod {
            // mit Always-on gibt es keinen Ruhezustand: blass
            knopf(RUHE + i as u32, zeile(150, i), if ruhe == s { 0xB8C8E0 } else { 0xE8E8E8 }, &dauer(s), 0x909090);
        } else {
            wahl(RUHE + i as u32, zeile(150, i), ruhe == s, &dauer(s));
        }
    }
    let l = |i: i32| (10 + i * 206, 200, 200, 40);
    // jeder Tipp einen Schritt weiter: aus, Uhr, Fotos
    let (stufe, s) = match (aod, m & FOTOS != 0) {
        (false, _) => (0, t("Always-on: off", "Dauerhaft zeigen: aus")),
        (true, false) => (1, t("Always-on: clock", "Dauerhaft zeigen: Uhr")),
        (true, true) => (2, t("Always-on: photos", "Dauerhaft zeigen: Fotos")),
    };
    wahl(ALWAYS_ON + (stufe + 1) % 3, l(0), aod, s);
    let pin = crate::sperre::PIN.load(Relaxed) != 0;
    wahl(PIN, l(1), pin, if pin { t("PIN: on (remove)", "PIN: an (entfernen)") } else { t("PIN: set...", "PIN: festlegen...") });
    wahl(JETZT_SPERREN, l(2), false, t("Lock now", "Jetzt sperren"));
}

/// WLAN-Liste ab der Zeile `y0` (auch in der Ersteinrichtung): Suchen und
/// Trennen oben rechts, Zustand, `zeilen` Netze, Blättern rechts.
pub(crate) fn wlan_liste(l: &crate::wlan::Liste, y0: i32, zeilen: usize, basis: u32) {
    use crate::wlan::{ANDERES, HOCH, RUNTER, SUCHEN, TRENNEN, VERGESSEN, ZEILE};
    const ZH: i32 = 40;
    let z = wlan::zustand();
    if wlan::vorhanden() {
        wahl(basis + SUCHEN, (476, y0 + 6, 146, 42), false, t("Search", "Suchen"));
        // verstecktes Netz: Die Suche zeigt es nicht (rechts von „<“ und
        // Titel der Seite)
        wahl(basis + ANDERES, (168, y0 + 6, 146, 42), false, t("Other network...", "Anderes Netz..."));
        if z.verbunden || z.verbindet {
            wahl(basis + TRENNEN, (322, y0 + 6, 146, 42), false, t("Disconnect", "Trennen"));
        }
    }
    let stand = crate::wlan::zustand_text();
    let stand = if z.verbunden { format!("{}: {stand}", t("Connected", "Verbunden")) } else { stand };
    text(12, y0 + 58, &super::kuerzen(&stand, 77), if z.verbunden { 0x2A7A3A } else { 0x404040 });
    let bekannt = wlan::bekannte();
    let mit = wlan::verbunden_mit();
    let ly = y0 + 80;
    for k in 0..zeilen {
        let y = ly + k as i32 * ZH;
        let Some(n) = l.netze.get(l.erste + k) else { break };
        let nr = (l.erste + k) as u32;
        let ist = mit.as_deref() == Some(n.ssid.as_str());
        let gemerkt = bekannt.contains(&n.ssid);
        feld(basis + ZEILE + nr, (8, y, 564, ZH - 4), if ist { 0xD6E6F6 } else { 0xFFFFFF });
        let balken = i32::from(wlan::balken(n.rssi));
        for i in 0..4 {
            let h = 6 + i * 4;
            rechteck((18 + i * 6, y + 27 - h, 4, h), if i >= balken { 0xC8C8C8 } else if ist { 0x3A7AC0 } else { 0x404040 });
        }
        text(52, y + 11, &super::kuerzen(&wlan::anzeigename(&n.ssid), 26), if n.sicherheit.unterstuetzt() { 0x101010 } else { 0x909090 });
        text(270, y + 11, &format!("{}{}", n.sicherheit.name(), if n.ax { " · Wi-Fi 6" } else { "" }), 0x606060);
        if ist {
            text(430, y + 11, t("connected", "verbunden"), 0x3A7AC0);
        } else if gemerkt {
            text(430, y + 11, t("saved", "gemerkt"), 0x606060);
        }
        if gemerkt {
            knopf(basis + VERGESSEN + nr, (528, y + 2, 40, ZH - 8), 0xE8D0D0, "x", 0x802020);
        }
    }
    if l.netze.len() > zeilen {
        let h = zeilen as i32 * ZH / 2 - 4;
        for (id, y, hoch) in [(HOCH, ly, true), (RUNTER, ly + h + 4, false)] {
            wahl(basis + id, (578, y, 44, h), false, "");
            crate::pfeil(600, y + h / 2, hoch, DUNKEL);
        }
    }
    if l.gesucht && l.suche.is_none() && l.netze.is_empty() && wlan::vorhanden() {
        text(12, ly + 12, t("No networks found.", "Keine Netze gefunden."), 0x808080);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede Seite hat ihre Kachel, und die Namen passen hinein.
    #[test]
    fn jede_seite_hat_eine_kachel() {
        for s in SEITEN.iter().skip(1) {
            assert!(KACHELN.iter().any(|k| k.0 == Some(s.0)), "{:?}", s.0);
        }
        assert!(KACHELN.iter().all(|k| breit(k.1) <= KW && breit(k.2) <= KW));
    }

    /// Ein Tipp auf die Mitte jedes Felds stellt genau dessen Wert ein.
    #[test]
    fn regler_trifft_jedes_feld() {
        for (min, max) in [(1, 10), (0, 10)] {
            let bw = 400 / (max - min + 1);
            for v in min..=max {
                let fx = REGLER.0 + (v - min) * bw + (bw - 4) / 2;
                assert_eq!(min + (crate::ui::regler_stelle(REGLER.0, REGLER.2, fx) * (max - min) + 500) / 1000, v);
            }
        }
    }
}
