//! Taskleiste (`@taskbar`, Z81): drei schwebende Glaskapseln über dem
//! Hintergrundbild – Startknopf, offene Programme, Zustand (Tastatur, WLAN,
//! Akku, Uhr). Sie liegt auf dem untersten Streifen des Bildschirms, den
//! grosse Fenster frei lassen.

use kern::ordnen::Ordnen;
use crate::shell::{self, Anwendung, LEISTE_H, bildschirm, starten};
use crate::ui::{self, Schrift, Zeichen};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use kern::glatt;
use kern::sys;
use kolibri::dekoder::Rgba;

pub(crate) const KNOPF_START: u32 = 2;
pub(crate) const KNOPF_TASTATUR: u32 = 3;
/// Uhr: langer Druck = Bildschirmfoto (P6), kurzer Tipp = Kalender (Z35).
pub(crate) const KNOPF_UHR: u32 = 4;
/// WLAN und Akku: öffnet die Schnelleinstellungen (Z81), im Stil „KolibriOS“
/// Einstellungen → WLAN.
pub(crate) const KNOPF_ZUSTAND: u32 = 5;
/// Z18: „+N“ – mehr Fenster als Platz; jeder Tipp holt das nächste davon.
pub const KNOPF_MEHR: u32 = 6;
/// Z161: freier Arbeitsspeicher – ein Tipp öffnet den Taskmanager.
const KNOPF_SPEICHER: u32 = 7;
pub(crate) const KNOPF_FENSTER: u32 = 100;

/// Logo unter den gemerkten Symbolen (hinter allen in icons32.png).
const LOGO: usize = 10_000;

/// Kapsel mit den Programmen: linker Rand, Breite je Programm.
const KAPSEL_X: i32 = 50;
const FELD: i32 = 44;
/// Oberkante und Höhe der Kapseln im Fenster der Leiste.
const OBEN: i32 = 4;
const HOCH: i32 = 40;
/// Kantenlänge der Symbole.
const SYMBOL: i32 = 28;

/// Z161: freien Arbeitsspeicher zeigen (Einstellungen → Personalisieren; ab
/// Werk aus, im Stil „KolibriOS“ nie). Idee und erste Fassung: erni4711.
pub static SPEICHER: AtomicBool = AtomicBool::new(false);
/// Breite der Anzeige und Abstand zwischen zwei Messungen (ms).
const SPEICHER_B: i32 = 46;
const SPEICHER_TAKT: u32 = 2000;

/// Freier Arbeitsspeicher in Zehntel-MB, wenn die Leiste ihn zeigen soll.
fn speicher_jetzt() -> Option<usize> {
    if !SPEICHER.load(Relaxed) || kern::thema::oldschool() {
        return None;
    }
    Some(zehntel(crate::taskmanager::frei()?))
}

fn zehntel(bytes: usize) -> usize {
    const MB: usize = 1024 * 1024;
    bytes / MB * 10 + bytes % MB * 10 / MB
}

/// „4,2 MB“, ab 10 MB ohne Nachkommastelle – so springt die Zahl nicht
/// ständig.
fn speicher_text(zehntel: usize) -> String {
    match zehntel {
        0..100 => format!("{}{}{} MB", zehntel / 10, kern::sprache::t(".", ","), zehntel % 10),
        _ => format!("{} MB", zehntel / 10),
    }
}

/// WLAN-Zustand für die Taskleiste: 0 = kein WLAN, sonst Bit 0 = vorhanden,
/// 1 = verbunden, 2 = verbindet, 3..5 = Balken.
pub fn wlan_stand() -> u32 {
    if !kern::wlan::vorhanden() {
        return 0;
    }
    let z = kern::wlan::zustand();
    1 | u32::from(z.verbunden) << 1 | u32::from(z.verbindet) << 2 | u32::from(kern::wlan::balken(z.rssi)) << 3
}

/// Zeichen zum WLAN-Zustand.
pub fn wlan_zeichen(stand: u32) -> Zeichen {
    match (stand & 2 != 0, stand & 4 != 0, stand >> 3 & 7) {
        (false, true, _) => Zeichen::Wlan0,
        (false, false, _) => Zeichen::WlanAus,
        (true, _, 0 | 1) => Zeichen::Wlan1,
        (true, _, 2) => Zeichen::Wlan2,
        _ => Zeichen::Wlan3,
    }
}

/// Mitte des Eintrags `i` in der Taskleiste (Tests, Autopilot).
pub fn fenster_eintrag_mitte(i: usize) -> (i32, i32) {
    if kern::thema::oldschool() {
        return crate::alt::fenster_eintrag_mitte(i);
    }
    let (_, h) = bildschirm();
    (KAPSEL_X + 2 + FELD / 2 + i as i32 * FELD, h - LEISTE_H / 2)
}

/// Mitte der Anzeige von WLAN und Akku (Tests, Autopilot); None ohne beide.
pub fn zustand_mitte() -> Option<(i32, i32)> {
    if kern::thema::oldschool() {
        return crate::alt::zustand_mitte();
    }
    let (w, h) = bildschirm();
    let r = rechts(w, crate::konfig::AKKU.load(Relaxed) <= 100, wlan_stand() != 0, false);
    r.wlan.or(r.akku).map(|x| ((x + r.uhr) / 2 - 4, h - LEISTE_H / 2))
}

/// Liegt `x` auf der Taste mit WLAN und Akku?
pub(crate) fn auf_zustand(x: i32) -> bool {
    if kern::thema::oldschool() {
        return crate::alt::zustand_mitte().is_some_and(|m| (x - m.0).abs() < 40);
    }
    let r = rechts(bildschirm().0, crate::konfig::AKKU.load(Relaxed) <= 100, wlan_stand() != 0, false);
    r.wlan.or(r.akku).is_some_and(|l| (l - 5..r.uhr - 5).contains(&x))
}

/// Lage der rechten Kapsel und ihrer Teile (x im Fenster der Leiste).
struct Rechts {
    x: i32,
    speicher: Option<i32>,
    wlan: Option<i32>,
    akku: Option<i32>,
    uhr: i32,
}

fn rechts(w: i32, akku: bool, wlan: bool, speicher: bool) -> Rechts {
    // Breite der Uhr fest nach „00:00“: sonst rückt alles jede Minute
    let mut x = w - 4 - 14 - glatt::breite(Schrift::TextFett, "00:00");
    let uhr = x;
    let mut teil = |da: bool, b: i32| {
        da.then(|| {
            x -= b + 9;
            x
        })
    };
    let akku = teil(akku, 28);
    let wlan = teil(wlan, 20);
    let speicher = teil(speicher, SPEICHER_B);
    Rechts { x: x - 9 - 42, speicher, wlan, akku, uhr }
}

/// Kennung des Aussehens (Stil, Design, Glas, Akzent, Symbole samt Tag auf dem
/// Kalender, Bild): ändert sie sich, gelten die gemerkten Symbole nicht mehr.
pub(crate) fn aussehen_stand() -> u32 {
    use kern::thema::{AKZENT, KLARHEIT, STIL};
    let teile = [STIL.load(Relaxed), u8::from(ui::farben().dunkel), KLARHEIT.load(Relaxed), AKZENT.load(Relaxed), crate::symbole::ART.load(Relaxed), crate::symbole::tag() as u8];
    teile.iter().fold(kern::glas::DESKTOP_STAND.load(Relaxed), |h, t| h.wrapping_mul(31).wrapping_add(u32::from(*t)))
}

/// Fenster der Programme in fester Reihenfolge (Start): ohne Dienste, deren
/// Fenster noch den Programmnamen tragen, und ohne das Startmenü (Q2.3).
pub(crate) fn programmfenster(eigen: u32) -> Vec<kern::fenster::FensterInfo> {
    let dienst = |name: &str| matches!(name, "@menu" | "@schnell" | "@ordner") || name == "@suche" && !kern::thema::oldschool();
    let dienste: Vec<u32> = kern::liste().iter().filter(|p| dienst(p.name)).map(|p| p.pid).collect();
    let mut liste: Vec<_> =
        sys::fenster_liste().into_iter().filter(|f| f.ebene == 0 && f.pid != eigen && !f.titel.starts_with('@') && !dienste.contains(&f.pid)).collect();
    liste.ordnen_je(|f| (f.pid, f.tid));
    // Z116: Rückfragen und Dialoge sind Fenster desselben Programms – ein
    // Eintrag genügt (im Stil „KolibriOS“ wie dort je Fenster einer)
    if !kern::thema::oldschool() {
        liste.dedup_by(|b, a| {
            let gleich = a.pid == b.pid;
            if gleich {
                a.aktiv |= b.aktiv;
                a.minimiert &= b.minimiert;
            }
            gleich
        });
    }
    liste
}

/// Die Fenster, für die der Eintrag von `slot` steht, das unterste zuerst.
fn zusammen(slot: usize) -> Vec<kern::fenster::FensterInfo> {
    let mut alle = sys::fenster_liste();
    let Some(pid) = alle.iter().find(|f| f.slot == slot).map(|f| f.pid) else { return Vec::new() };
    alle.retain(|f| if kern::thema::oldschool() { f.slot == slot } else { f.pid == pid && f.ebene == 0 });
    alle.ordnen_je(|f| f.tid);
    alle
}

/// Das Programm mit dem Fenster `slot` nach vorne holen, samt Rückfrage.
pub(crate) fn fenster_nach_vorn(slot: usize) {
    zusammen(slot).iter().for_each(|f| _ = sys::minimieren(2, f.slot as u32));
}

/// Das Programm mit dem Fenster `slot` schliessen: eine offene Rückfrage
/// zuerst, sonst bemerkte es den Druck erst nach ihr.
pub(crate) fn schliessen(slot: usize) {
    zusammen(slot).iter().rev().for_each(|f| _ = kern::fenster::knopf_druecken_in(f.slot, 1));
}

/// Alle Fenster des Programms `pid` schliessen wie mit dem ×; false = es hat
/// keine.
pub(crate) fn programm_schliessen(pid: u32) -> bool {
    let mut alle = sys::fenster_liste();
    alle.retain(|f| f.pid == pid && f.ebene == 0);
    alle.ordnen_je(|f| f.tid);
    alle.iter().rev().for_each(|f| _ = kern::fenster::knopf_druecken_in(f.slot, 1));
    !alle.is_empty()
}

/// Symbol des Programms `pid`.
pub(crate) fn symbol_von(pid: u32) -> usize {
    let programme = kern::liste();
    symbol_des(programme.iter().find(|p| p.pid == pid).map_or("", |p| p.name))
}

/// Symbol des Programms `name`.
pub(crate) fn symbol_des(name: &str) -> usize {
    let anw: Vec<Anwendung> = shell::anwendungen();
    anw.iter().find(|a| a.programm == name).map_or_else(|| ohne_eintrag(name), |a| a.symbol)
}

/// Symbol eines Programms, das nicht im Startmenü steht.
fn ohne_eintrag(name: &str) -> usize {
    match name {
        "taskmanager" => 57,
        "bildbetrachter" => 70,
        "pdfbetrachter" => 73,
        "browser" => 125,
        "info" | "ersteinrichtung" | "@meldung" => 113,
        _ => 2,
    }
}

/// Gemerkte Symbole begrenzen: Sind es viele, bleiben nur die `noetig`en.
/// Dauerprobe 23.12.: Die Leiste hob das Symbol jedes je geöffneten Programms
/// auf; nach etwa 35 verschiedenen war ihr Heap voll, und sie stürzte ab.
pub(crate) fn aufraeumen(symbole: &mut Vec<(usize, Rgba)>, noetig: impl Fn(usize) -> bool) {
    if symbole.len() > 12 {
        symbole.retain(|(i, _)| noetig(*i));
    }
}

/// Farben der ganzen Leiste samt Insel: dunkles Glas über einem dunklen
/// Hintergrundbild, auch im hellen Design.
pub(crate) fn farben_hier(k: Option<&kern::glas::Kulisse>, w: i32, y0: i32) -> &'static kern::thema::Farben {
    kern::thema::farben_ueber(k, (0, y0, w, LEISTE_H))
}

/// Was in der Leiste schon gezeichnet steht: Sie wechselt oft, aber meist nur
/// an einer Stelle. Ganz neu kostet sie am Waveshare rund 100 ms Rechenzeit,
/// gerade wenn ein Programm startet.
#[derive(Default)]
struct Gezeichnet {
    /// Aussehen und Teilung der Leiste; ändert es sich, ist alles neu
    aussehen: Option<(u32, i32)>,
    /// Einträge (Symbol, aktiv, minimiert), „+N“ und Ende der Kapsel
    eintraege: (Vec<(usize, bool, bool)>, usize, i32),
    /// Uhr, freier Speicher, WLAN, Akku, Punkt
    rechts: (String, Option<String>, u32, u8, bool),
}

/// Zeichnet die Leiste; liefert alle Fenster der Liste und die Slots der
/// Fenster ohne eigenen Eintrag (hinter „+N“).
/// `symbole`: schon vergrösserte Programmsymbole (Index, Bild) im Heap der
/// Taskleiste, siehe [`aufraeumen`]. `da`: was davon schon da steht.
fn zeichnen(w: i32, y0: i32, eigen: u32, symbole: &mut Vec<(usize, Rgba)>, insel: bool, speicher: Option<&str>, da: &mut Gezeichnet) -> (Vec<kern::fenster::FensterInfo>, Vec<usize>) {
    if kern::thema::oldschool() {
        *da = Gezeichnet::default();
        return crate::alt::leiste_zeichnen(w, y0, eigen, symbole);
    }
    let k = kern::glas::desktop();
    let k = k.as_deref();
    let f = farben_hier(k, w, y0);
    let schirm = (0, y0);
    let liste = programmfenster(eigen);
    let akku = crate::konfig::AKKU.load(Relaxed);
    let wlan = wlan_stand();
    let r = rechts(w, akku <= 100, wlan != 0, speicher.is_some());
    let reserve = if insel { crate::insel::RESERVE } else { 0 };
    let platz = ((r.x - 6 - KAPSEL_X - 4 - reserve) / FELD).max(1) as usize;
    // Z18: passen nicht alle, wird der letzte Platz „+N“
    let sichtbar = if liste.len() > platz { platz - 1 } else { liste.len() };
    let verdeckt: Vec<usize> = liste.iter().skip(sichtbar).map(|f| f.slot).collect();
    let felder = sichtbar + usize::from(!verdeckt.is_empty());
    // Z85: dazwischen steht die Glas-Insel
    let links = KAPSEL_X + if felder > 0 { felder as i32 * FELD + 10 } else { 0 };
    crate::insel::FREI.store((links as u32) << 16 | (r.x - 6) as u32, Relaxed);
    let mut eintraege: Vec<usize> = liste.iter().take(sichtbar).map(|f| symbol_von(f.pid)).collect();
    let kapsel = if felder > 0 { KAPSEL_X + felder as i32 * FELD + 4 } else { KAPSEL_X };
    let jetzt = Gezeichnet {
        aussehen: Some((aussehen_stand() ^ kern::sprache::aktuell() as u32, r.x)),
        eintraege: (liste.iter().zip(&eintraege).map(|(f, &s)| (s, f.aktiv && !f.minimiert, f.minimiert)).collect(), verdeckt.len(), kapsel),
        rechts: (String::new(), speicher.map(str::to_string), wlan, akku, crate::notify::UNGELESEN.load(Relaxed) != 0),
    };
    aufraeumen(symbole, |i| i >= LOGO || eintraege.contains(&i));
    let mut bild = |i: usize| match symbole.iter().position(|(n, _)| *n == i) {
        Some(p) => p,
        None => {
            // Startknopf: Logo von ESP32-OS (LOGO, im dunklen Design LOGO + 1)
            symbole.push((i, if i >= LOGO { shell::logo_auf(f, SYMBOL as u32) } else { crate::symbole::ohne_platte(f, i, SYMBOL) }));
            symbole.len() - 1
        }
    };
    let start = bild(LOGO + usize::from(f.dunkel));
    eintraege.iter_mut().for_each(|e| *e = bild(*e));
    let bcd = |v: u32| (v >> 4) * 10 + (v & 15);
    let zeit = sys::uhrzeit();
    let uhr = format!("{:02}:{:02}", bcd(zeit & 0xFF), bcd(zeit >> 8 & 0xFF));
    let mehr = format!("+{}", verdeckt.len());
    let neu = jetzt.rechts.4;
    let jetzt = Gezeichnet { rechts: (uhr.clone(), jetzt.rechts.1, wlan, akku, neu), ..jetzt };
    // Abschnitte, die sich geändert haben (x, Breite). Die Schatten der
    // Kapseln reichen 9 Punkte weit und dürfen über die Grenzen gehen: In
    // jedem Abschnitt entsteht alles, nur beschnitten.
    let mut teile: Vec<(i32, i32)> = Vec::with_capacity(2);
    if da.aussehen != jetzt.aussehen {
        teile.push((0, w));
    } else {
        if da.eintraege != jetzt.eintraege {
            let von = KAPSEL_X - 10;
            teile.push((von, (da.eintraege.2.max(kapsel) + 10).min(r.x - 10) - von));
        }
        if da.rechts != jetzt.rechts {
            teile.push((r.x - 10, w - r.x + 10));
        }
    }
    *da = jetzt;

    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (y0 as u32) << 16 | (LEISTE_H - 1) as u32, 0x01_000000, 0, None);
    for &(tx, tb) in &teile {
        sys::malbereich(Some((tx, 0, tb, LEISTE_H)));
        sys::malen(|z| {
            match k {
                Some(k) => k.einsetzen(z, (0, 0, w, LEISTE_H), schirm),
                None => z.fuellen565(0, 0, w, LEISTE_H, kern::grafik::zu565(f.grund)),
            }
            ui::z_glas(z, (4, OBEN, HOCH, HOCH), HOCH / 2, &f.leiste, k, schirm, true);
            ui::z_symbol(z, &symbole[start].1, 24 - SYMBOL / 2, OBEN + 6);
        });
        sys::malen(|z| {
            if felder > 0 {
                ui::z_glas(z, (KAPSEL_X, OBEN, felder as i32 * FELD + 4, HOCH), HOCH / 2, &f.leiste, k, schirm, true);
            }
            for (i, (fe, s)) in liste.iter().zip(&eintraege).enumerate() {
                let cx = KAPSEL_X + 2 + FELD / 2 + i as i32 * FELD;
                let b = &symbole[*s].1;
                ui::z_symbol_mitte(z, b, cx, OBEN + 4 + SYMBOL / 2);
                // aktiv: Strich darunter; offen: Punkt; minimiert: nichts
                if fe.aktiv && !fe.minimiert {
                    ui::z_schleier(z, (cx - 7, OBEN + 34, 14, 3), 1, (kern::thema::akzent_text_auf(f), 256));
                } else if !fe.minimiert {
                    ui::z_schleier(z, (cx - 1, OBEN + 34, 3, 3), 1, (f.text, 150));
                }
            }
            if !verdeckt.is_empty() {
                let x = KAPSEL_X + 2 + sichtbar as i32 * FELD;
                ui::z_mitte(z, x, OBEN + HOCH / 2, FELD, Schrift::TextFett, &mehr, f.text);
            }
        });
        sys::malen(|z| {
            let cy = OBEN + HOCH / 2;
            ui::z_glas(z, (r.x, OBEN, w - 4 - r.x, HOCH), HOCH / 2, &f.leiste, k, schirm, true);
            ui::z_zeichen(z, r.x + 24, cy, 20, Zeichen::Tastatur, f.text);
            ui::z_senkrecht(z, f, r.x + 43, cy - 8, 16);
            if let (Some(x), Some(s)) = (r.speicher, speicher) {
                ui::z_mitte(z, x, cy - 7, SPEICHER_B, Schrift::KleinFett, s, f.text);
                ui::z_mitte(z, x, cy + 8, SPEICHER_B, Schrift::Klein, kern::sprache::t("free", "frei"), f.text2);
            }
            if let Some(x) = r.wlan {
                ui::z_zeichen(z, x + 10, cy - 1, 20, wlan_zeichen(wlan), if wlan & 2 != 0 { f.text } else { f.text2 });
            }
            if let Some(x) = r.akku {
                ui::z_akku(z, f, x, cy, akku);
            }
            ui::z_text(z, r.uhr, cy, 60, Schrift::TextFett, &uhr, f.text);
            // Z90: ungelesene Mitteilungen (mit Luft zum runden Rand)
            if neu {
                z.scheibe(w - 14, OBEN + 10, 8, kern::thema::akzent());
            }
        });
    }
    sys::malbereich(None);
    ui::ziel(KNOPF_START, (0, 0, 48, LEISTE_H));
    for (i, fe) in liste.iter().take(sichtbar).enumerate() {
        // Knopf nach dem Fenster-Slot, nicht nach der Stelle in der Liste: ein
        // Tipp während des Neuzeichnens trifft sonst bei gleichzeitig
        // geschlossenem Fenster das nächste (Review Q2, Befund 6)
        ui::ziel(KNOPF_FENSTER + fe.slot as u32, (KAPSEL_X + 2 + i as i32 * FELD, 2, FELD, LEISTE_H - 4));
    }
    if !verdeckt.is_empty() {
        ui::ziel(KNOPF_MEHR, (KAPSEL_X + 2 + sichtbar as i32 * FELD, 2, FELD, LEISTE_H - 4));
    }
    ui::ziel(KNOPF_TASTATUR, (r.x, 2, 44, LEISTE_H - 4));
    if let Some(x) = r.speicher {
        ui::ziel(KNOPF_SPEICHER, (x - 5, 2, SPEICHER_B + 9, LEISTE_H - 4));
    }
    if let Some(x) = r.wlan.or(r.akku) {
        ui::ziel(KNOPF_ZUSTAND, (x - 5, 2, r.uhr - x, LEISTE_H - 4));
    }
    ui::ziel(KNOPF_UHR, (r.uhr - 5, 2, w - r.uhr + 5, LEISTE_H - 4));
    sys::neuzeichnen(2);
    (liste, verdeckt)
}

/// Fenster des Programms `name` nach vorn holen; false, wenn es keins hat.
/// Am Programm erkannt, nicht am Titel (der hängt an der Sprache beim letzten
/// Zeichnen).
pub fn nach_vorn(name: &str) -> bool {
    let slot = fenster_von(name);
    slot.into_iter().for_each(fenster_nach_vorn);
    slot.is_some()
}

/// Hat das Programm `name` ein Fenster (das sich nicht gerade schliesst)?
pub(crate) fn offen(name: &str) -> bool {
    fenster_von(name).is_some()
}

fn fenster_von(name: &str) -> Option<usize> {
    let pids: Vec<u32> = kern::liste().into_iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    sys::fenster_liste().into_iter().find(|f| pids.contains(&f.pid) && !kern::fenster::schliesst(f.slot)).map(|f| f.slot)
}

/// Z156: Menü des Eintrags in der Taskleiste (langer Druck): nach vorn, neues
/// Fenster, schliessen. Argument: Slot des Fensters. Ein eigenes Programm, die
/// Leiste mit der Uhr läuft weiter.
pub fn eintrag_menue() {
    use kern::sprache::t;
    let Ok(slot) = kern::argumente().trim().parse::<usize>() else { return };
    let von = |slot: usize| sys::fenster_liste().into_iter().find(|f| f.slot == slot);
    let Some(f) = von(slot) else { return };
    let programm = kern::liste().iter().find(|p| p.pid == f.pid).map_or("", |p| p.name);
    let app = shell::anwendungen().into_iter().find(|a| a.programm == programm);
    let name = app.as_ref().map_or(f.titel.clone(), |a| a.name().to_string());
    // im Stil „KolibriOS“ wie früher nur der Name; sonst sagt der Eintrag, was
    // er tut (die Leiste selbst zeigt nur Symbole)
    let zeigen = if kern::thema::oldschool() { name } else { zeigen_text(&name) };
    let mut eintraege = vec![zeigen.as_str()];
    eintraege.extend(app.is_some().then(|| t("New window", "Neues Fenster")));
    // (zuunterst, gleich über dem Finger)
    eintraege.push(t("Close", "Schliessen"));
    let (_, h) = bildschirm();
    let hoch = kolibri::dialog::kontextmenue_lage(0, 0, &eintraege).3;
    // (im Slot kann inzwischen ein anderes Programm sein)
    let pid = f.pid;
    let da = move || von(slot).is_some_and(|g| g.pid == pid);
    let wahl = kolibri::dialog::kontextmenue_solange((sys::maus(0) >> 16) as i32 - 40, h - LEISTE_H - 4 - hoch, &eintraege, da);
    if !da() {
        return;
    }
    match (wahl, app) {
        (Some(0), _) => fenster_nach_vorn(slot),
        (Some(1), Some(a)) => shell::neu_starten(a.programm),
        (Some(_), _) => schliessen(slot),
        _ => {}
    }
}

/// Erster Eintrag im Menü der Leiste: „Notizen anzeigen“.
pub fn zeigen_text(name: &str) -> String {
    let s = if kern::sprache::aktuell() == kern::sprache::Sprache::Deutsch { format!("{name} anzeigen") } else { format!("Show {name}") };
    // (der Titel eines fremden Fensters kann lang sein)
    if glatt::breite(Schrift::Text, &s) > 240 { kern::sprache::t("Show window", "Fenster anzeigen").to_string() } else { s }
}

/// Hinweise zu Gesten zeigen (nur am Gerät; Tests stellen es eigens an).
pub static HINWEISE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(cfg!(target_os = "espidf"));

/// Z86: Beim ersten zweiten Fenster einmal sagen, dass Wischen die Übersicht
/// öffnet – von selbst fände das niemand.
fn hinweis_uebersicht(fenster: usize) {
    const SCHLUESSEL: &str = "hint_overview";
    if fenster < 2 || kern::thema::oldschool() || !HINWEISE.swap(false, Relaxed) || crate::konfig::widget_lesen(SCHLUESSEL).is_some() {
        return;
    }
    crate::konfig::widget_speichern(SCHLUESSEL, "1");
    let text = kern::sprache::t("Swipe up from the taskbar to see all open windows.", "Von der Taskleiste nach oben wischen zeigt alle offenen Fenster.");
    let _ = kern::datei::starten("/sys/@notify", &format!("'{text}' -I"));
}

/// Z100: Sobald es zum ersten Mal irgendwo zurückgeht, einmal sagen, dass das
/// auch der Finger vom Rand her kann.
fn hinweis_zurueck() {
    const SCHLUESSEL: &str = "hint_back";
    if !HINWEISE.load(Relaxed) || !sys::eingabe::zurueck_da() || crate::konfig::widget_lesen(SCHLUESSEL).is_some() {
        return;
    }
    // (höchstens ein Hinweis je Start)
    HINWEISE.store(false, Relaxed);
    crate::konfig::widget_speichern(SCHLUESSEL, "1");
    let text = kern::sprache::t("Swipe in from the left edge to go back.", "Vom linken Rand nach innen wischen geht zurück.");
    let _ = kern::datei::starten("/sys/@notify", &format!("'{text}' -I"));
}

/// Z110: Liegen zum ersten Mal Widgets übereinander, einmal sagen, wie man
/// blättert (sonst sähe es aus, als fehlte eines).
fn hinweis_stapel() {
    const SCHLUESSEL: &str = "hint_stack";
    if !HINWEISE.load(Relaxed) || !crate::shell::STAPEL_DA.load(Relaxed) || crate::konfig::widget_lesen(SCHLUESSEL).is_some() {
        return;
    }
    HINWEISE.store(false, Relaxed);
    crate::konfig::widget_speichern(SCHLUESSEL, "1");
    let text = kern::sprache::t("Swipe up on the widget with the dots to see the next one.", "Auf dem Widget mit den Punkten nach oben wischen zeigt das nächste.");
    let _ = kern::datei::starten("/sys/@notify", &format!("'{text}' -I"));
}

/// Wer von einer Fassung ohne Stile kommt, behält „KolibriOS“ – und erfährt
/// einmal, dass es andere gibt. (Neu eingerichtet: dort wählt man ihn.)
fn hinweis_stile() {
    const SCHLUESSEL: &str = "hint_styles";
    let lesen = crate::konfig::widget_lesen;
    if !HINWEISE.load(Relaxed) || !kern::thema::oldschool() || lesen("style").is_some() || lesen("setup").is_none() || lesen(SCHLUESSEL).is_some() {
        return;
    }
    crate::konfig::widget_speichern(SCHLUESSEL, "1");
    // bleibt, bis man darauf tippt
    let text = kern::sprache::t("New: Liquid Glass and Plain. Choose your look in Settings, Personalise.", "Neu: Liquid Glass und Schlicht. Wählen unter Einstellungen, Aussehen.");
    let _ = kern::datei::starten("/sys/@notify", &format!("'{text}' -dI >einstellungen style"));
}

/// Rollschritte auf der Leiste (Ereignis 6) zu einem Wisch nach oben
/// zusammenzählen: true, sobald die Übersicht aufgehen soll (einmal je
/// Wisch). Liegt der Finger noch, gleich beim ersten Schritt: Sie folgt ihm
/// und geht wieder zu, wenn er umkehrt.
pub(crate) fn nach_oben_gewischt(wisch: &mut (i32, u32)) -> bool {
    // (Inhalt weiter = positive Schritte)
    let sy = sys::maus(7) as i16 as i32;
    let jetzt = sys::zeitzaehler();
    // (umgekehrt: Der nächste Schritt nach oben zählt wieder)
    if jetzt.wrapping_sub(wisch.1) > 40 || sy < 0 {
        wisch.0 = 0;
    }
    *wisch = (wisch.0 + sy.max(0), jetzt);
    let weit = wisch.0 >= if sys::eingabe::beruehrung().is_some() { 1 } else { 3 };
    if weit {
        wisch.0 = -1000;
    }
    weit
}

/// Taskleiste: immer oben, Arbeitsfläche ohne Leiste.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn taskbar() {
    let (w, h) = bildschirm();
    let y0 = h - LEISTE_H;
    let eigen = kern::eigene_pid().unwrap_or(0);
    // (Rollen, nur über der Leiste: nach oben wischen öffnet die Übersicht)
    sys::maske(0x4000_0027);
    // Arbeitsfläche (48.6): maximierte Fenster lassen die Leiste frei
    sys::stil(6, (w - 1) as u32, (y0 - 1) as u32, &mut []);
    let mut liste = Vec::new();
    let mut verdeckt: Vec<usize> = Vec::new();
    let mut erst = true;
    let mut letzte = (u32::MAX, Vec::new(), 0, (false, false), None);
    // Z161: Anzeige des freien Speichers und wann zuletzt gemessen
    let (mut speicher, mut gemessen) = (None, None);
    let mut symbole: Vec<(usize, Rgba)> = Vec::new();
    let mut da = Gezeichnet::default();
    // Symbole des Startmenüs, die noch auszupacken sind
    let mut vorrat = Vec::new();
    let (mut glas_fehlt, mut rahmen_teil) = (false, 0);
    // Wischen auf der Leiste: Summe der Rollschritte und wann zuletzt
    let mut wisch = (0, 0u32);
    // Z122: Startmenü in Ruhe vorzeichnen
    let mut ruhe = crate::startmenue::Ruhe::default();
    // S1: Änderungen der Fensterliste sofort (Ereignis statt Abfrage)
    sys::fensterliste_beobachten();
    loop {
        let mut e = sys::warte_ereignis_max(match (vorrat.is_empty() && !glas_fehlt, ruhe.gleich()) {
            (false, _) if kern::start_laeuft() => 10,
            (false, _) => 3,
            (_, true) => 10,
            _ => 50,
        });
        // Ändert sich die Fensterliste, während die Leiste zeichnet, geht das
        // Ereignis verloren (der Beginn des Zeichnens löscht es): Ohne diesen
        // Blick käme der neue Eintrag erst nach allem, was unten in Ruhe
        // vorgerechnet wird
        if e == 0 && kern::fenster::LISTE_GEAENDERT_MS.load(Relaxed) != 0 {
            e = 1;
        }
        // (vor dem Blick auf die Liste: Was danach kommt, meldet sich wieder)
        let geaendert = if e == 1 { kern::fenster::LISTE_GEAENDERT_MS.swap(0, Relaxed) } else { 0 };
        // (ging ein Programm zu, ist vielleicht wieder Platz für das Glas)
        glas_fehlt |= geaendert != 0 && !kern::thema::oldschool();
        if e == 0 && glas_fehlt && !kern::start_laeuft() {
            // Den Rahmen der Fenster vorrechnen, Teil für Teil, und die
            // Seitenleisten der beiden meistbenutzten Programme: das nächste
            // öffnet dann schneller
            // Dann das Glas unter allem, was rollt
            glas_fehlt = kern::fenster::rahmen_vorrechnen(rahmen_teil) || rahmen_teil < 12 || kern::glasbild::weiter();
            if let Some(l) = [crate::einstellungen::leiste(), crate::dateimanager::seite()].get(rahmen_teil.wrapping_sub(8)) {
                kern::fenster::flaeche_vorrechnen(*l, 16, &ui::farben().seite);
            }
            // Was „Einstellungen“ und „Info“ beim ersten Mal rechnen
            match rahmen_teil {
                10 => crate::einstellungen::geraet_vorbereiten(),
                11 => drop(crate::shell::logo(crate::shell::LOGO_INFO)),
                _ => {}
            }
            rahmen_teil += 1;
            continue;
        }
        if e == 0
            && let Some(v) = vorrat.pop()
        {
            crate::startmenue::vorladen(v);
            continue;
        }
        // Wecker der Uhr (A3) – klingelt auch, wenn die Uhr nicht offen ist
        crate::uhr::wecker_pruefen();
        // Z60: Termin-Erinnerungen (liest die Datei einmal je Minute)
        crate::termine::pruefen();
        // Z78: Sicherung auf die SD-Karte (startet nur ein Programm)
        crate::sicherung::automatisch();
        hinweis_uebersicht(liste.len());
        hinweis_zurueck();
        hinweis_stapel();
        // Z85: Glas-Insel starten, wenn im Hintergrund etwas läuft
        let insel = crate::insel::pflegen();
        let jetzt = (sys::zeit_ns() / 1_000_000) as u32;
        let an = SPEICHER.load(Relaxed) && !kern::thema::oldschool();
        if an != speicher.is_some() || gemessen.is_none_or(|g| jetzt.wrapping_sub(g) >= SPEICHER_TAKT) {
            speicher = speicher_jetzt().map(speicher_text);
            gemessen = Some(jetzt);
        }
        // Uhrzeit 0x00SSMMHH: nur Stunden und Minuten zählen
        let stand = (
            sys::uhrzeit() & 0xFFFF | u32::from(crate::konfig::AKKU.load(Relaxed)) << 16 | wlan_stand() << 24,
            // Extremtest 06.12.: der ganze Stand je Fenster – eine Summe sah
            // nicht, welches Fenster aktiv ist (nach einem Wechsel galt das
            // vorige noch als aktiv, sein Eintrag minimierte statt nach vorn)
            // (nur, was die Leiste zeigt: das Startmenü zählt nicht mit)
            programmfenster(eigen).iter().map(|f| (f.slot, f.aktiv, f.minimiert)).collect::<Vec<_>>(),
            aussehen_stand(),
            (insel, crate::notify::UNGELESEN.load(Relaxed) != 0),
            speicher.clone(),
        );
        ruhe.pruefen(&stand.1, stand.2);
        match e {
            1 => {
                let m = geaendert;
                // Beim Öffnen eines Programms ändert sich die Fensterliste
                // mehrmals (angelegt, Titel, aktiv). Zu sehen ist davon hier
                // nur wenig – ohne Unterschied nicht neu zeichnen, das hielte
                // das Programm auf (der alte Stil zeigt auch die Titel)
                if m != 0 && !erst && stand == letzte && !kern::thema::oldschool() {
                    continue;
                }
                if stand.2 != letzte.2 {
                    symbole.clear();
                    glas_fehlt = !kern::thema::oldschool();
                    rahmen_teil = 0;
                    vorrat = if kern::thema::oldschool() { Vec::new() } else { crate::startmenue::vorrat() };
                }
                // Der Kern verlangt es (nicht nur die Fensterliste): alles
                if m == 0 {
                    da = Gezeichnet::default();
                }
                if erst {
                    sys::fensterebene(2, u32::MAX, 1);
                }
                (liste, verdeckt) = zeichnen(w, y0, eigen, &mut symbole, insel, speicher.as_deref(), &mut da);
                letzte = stand.clone();
                // S1-Messung: Eintrag gezeichnet – wie lange nach der
                // Änderung der Fensterliste (Log, am Board ausgewertet)
                if m != 0 && !erst {
                    let jetzt = (sys::zeit_ns() / 1_000_000) as u32 | 1;
                    sys::debug_text(&format!("Taskleiste: Eintrag {} ms nach der Fensteränderung\n", jetzt.wrapping_sub(m)));
                }
                if erst {
                    hinweis_stile();
                    erst = false;
                }
            }
            3 => {
                let k = sys::knopf_id();
                let (id, rechts) = (k >> 8, k & 2 != 0);
                match id {
                    KNOPF_START => starten("@menu"),
                    // auf dem leeren Desktop schriebe sie ins Nichts: die Suche
                    KNOPF_TASTATUR if !kern::thema::oldschool() && !sys::tastatur_soll().0 && !sys::fenster_liste().iter().any(|f| f.ebene >= 0 && !f.minimiert && !f.titel.starts_with('@')) => starten("@suche"),
                    KNOPF_TASTATUR => sys::tastatur_umschalten(),
                    // langer Druck auf die Uhr = Bildschirmfoto
                    KNOPF_UHR if rechts => starten("@screenshot"),
                    // Punkt bei der Uhr: der Tipp zeigt, was neu ist (Z90)
                    KNOPF_UHR if !kern::thema::oldschool() && crate::notify::UNGELESEN.load(Relaxed) != 0 => starten("@schnell"),
                    // kurzer Tipp: Kalender – ist er schon offen, nach vorne
                    KNOPF_UHR => {
                        if !nach_vorn("kalender") {
                            starten("kalender");
                        }
                    }
                    KNOPF_ZUSTAND if kern::thema::oldschool() => {
                        let _ = crate::einstellungen::oeffnen("wifi");
                    }
                    KNOPF_ZUSTAND => starten("@schnell"),
                    KNOPF_SPEICHER => {
                        if !nach_vorn("taskmanager") {
                            starten("taskmanager");
                        }
                    }
                    KNOPF_MEHR if !kern::thema::oldschool() => starten("@uebersicht"),
                    KNOPF_MEHR => {
                        // nach dem aktiven der verdeckten Fenster das nächste
                        // (reihum), sonst das erste
                        let jetzt = sys::fenster_liste();
                        let aktiv = verdeckt.iter().position(|&s| jetzt.iter().any(|f| f.slot == s && f.aktiv && !f.minimiert));
                        let n = verdeckt.len();
                        if let Some(&slot) = (0..n).map(|k| &verdeckt[(aktiv.map_or(0, |a| a + 1) + k) % n]).find(|&&s| jetzt.iter().any(|f| f.slot == s)) {
                            sys::minimieren(2, slot as u32);
                        }
                    }
                    id if id >= KNOPF_FENSTER => {
                        // aktiv → minimieren, sonst (und aus der Übersicht)
                        // nach vorne – nach dem Stand von jetzt, nicht dem
                        // der letzten Zeichnung
                        let slot = (id - KNOPF_FENSTER) as usize;
                        if rechts && !kern::thema::oldschool() {
                            let _ = kern::datei::starten("/sys/@leistenmenue", &slot.to_string());
                        } else if liste.iter().any(|f| f.slot == slot) {
                            let alle = zusammen(slot);
                            if alle.iter().any(|f| f.aktiv && !f.minimiert) && !crate::uebersicht::war_offen() {
                                alle.iter().rev().for_each(|f| _ = sys::minimieren(0, f.slot as u32));
                            } else {
                                fenster_nach_vorn(slot);
                            }
                        }
                    }
                    _ => {}
                }
            }
            6 => {
                if nach_oben_gewischt(&mut wisch) && !kern::thema::oldschool() && !liste.is_empty() {
                    starten("@uebersicht");
                }
            }
            _ => {}
        }
        if stand != letzte {
            if stand.2 != letzte.2 {
                symbole.clear();
            }
            letzte = stand;
            (liste, verdeckt) = zeichnen(w, y0, eigen, &mut symbole, insel, speicher.as_deref(), &mut da);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeichen_zum_wlan() {
        assert_eq!(wlan_zeichen(1), Zeichen::WlanAus);
        assert_eq!(wlan_zeichen(1 | 4), Zeichen::Wlan0);
        assert_eq!(wlan_zeichen(1 | 2 | 1 << 3), Zeichen::Wlan1);
        assert_eq!(wlan_zeichen(1 | 2 | 4 << 3), Zeichen::Wlan3);
    }

    #[test]
    fn rechte_kapsel_passt() {
        let r = rechts(640, true, true, false);
        assert!(r.x > 640 - 200 && r.wlan.unwrap() < r.akku.unwrap() && r.akku.unwrap() < r.uhr);
        // ohne Akku und WLAN rückt alles nach rechts
        assert!(rechts(640, false, false, false).x > r.x + 60);
        // mit dem freien Speicher bleiben die übrigen Teile stehen
        let s = rechts(640, true, true, true);
        assert_eq!((s.wlan, s.akku, s.uhr), (r.wlan, r.akku, r.uhr));
        assert_eq!(s.speicher.unwrap(), s.wlan.unwrap() - 9 - SPEICHER_B);
    }

    #[test]
    fn freier_speicher_passt_in_sein_feld() {
        assert_eq!((zehntel(0), zehntel(1024 * 1024), zehntel(4_404_019)), (0, 10, 41));
        assert_eq!((speicher_text(42), speicher_text(99), speicher_text(100), speicher_text(318)), ("4.2 MB".into(), "9.9 MB".into(), "10 MB".into(), "31 MB".into()));
        for n in 0..320 {
            let b = glatt::breite(Schrift::KleinFett, &speicher_text(n));
            assert!(b <= SPEICHER_B, "{n}: {b}");
        }
    }
}
