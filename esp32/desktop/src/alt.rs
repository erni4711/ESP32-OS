//! Stil „KolibriOS“ (intern `oldschool`): die Oberfläche, wie sie vor Z81
//! aussah – Taskleiste, Startmenü, Schreibtisch mit Widgets, Meldungen, Suche,
//! Info, Sperre (`alt/sperrbild.rs`) und die Seiten der Einstellungen
//! (`alt/seiten.rs`).
//!
//! Hier steht nur das Zeichnen samt den Lagen der Knöpfe. Die Dienste rufen es
//! auf, solange [`kern::thema::oldschool`] gilt; Ereignisse und Kennungen der
//! Knöpfe sind dieselben wie in den anderen Stilen. Der Stil kann jederzeit
//! wechseln: Jedes Bild entsteht ganz neu aus dem, was gerade gilt.

pub mod seiten;
pub mod sperrbild;

use crate::shell::{self, Anwendung, LEISTE_H, NAME, VERSION, bild_auf, bildschirm, name, symbol};
use crate::ui::{self, Lage, Schrift};
use core::sync::atomic::Ordering::Relaxed;
use kern::fenster::FensterInfo;
use kern::grafik::{Zeichner, zu565};
use kern::sprache::t;
use kern::sys;
use kolibri::dekoder::Rgba;

const GRAU: u32 = 0xD8D8D8;
/// Grund von Menü und Suche.
const HELL: u32 = 0xF4F4F4;

// ------------------------------------------------------------- Bausteine

/// Text 8 × 16 über die Systemfunktion (folgt dem dunklen Design).
pub(crate) fn text(x: i32, y: i32, s: &str, farbe: u32) {
    text_mal(x, y, s, farbe, 1);
}

/// Text, `faktor`-fach vergrössert.
pub(crate) fn text_mal(x: i32, y: i32, s: &str, farbe: u32, faktor: u32) {
    sys::text((x as u32) << 16 | y as u32 & 0xFFFF, 0x3000_0000 | (faktor - 1) << 24 | farbe & 0xFF_FFFF, s.as_bytes(), s.chars().count() as u32, 0);
}

/// Breite eines Textes in der Schrift 8 × 16.
pub(crate) fn breit(s: &str) -> i32 {
    8 * s.chars().count() as i32
}

/// Auf `max` Zeichen kürzen („..“ am Ende).
pub(crate) fn kuerzen(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max.saturating_sub(2)).chain("..".chars()).collect() }
}

pub(crate) fn rechteck((x, y, w, h): Lage, farbe: u32) {
    if w > 0 && h > 0 {
        sys::rechteck((x as u32) << 16 | w as u32, (y as u32) << 16 | h as u32, farbe);
    }
}

/// Knopf ohne Beschriftung (`id` mit Bit 30: unsichtbar).
pub(crate) fn feld(id: u32, (x, y, w, h): Lage, farbe: u32) {
    sys::knopf((x as u32) << 16 | (w - 1) as u32, (y as u32) << 16 | (h - 1) as u32, id, farbe);
}

/// Knopf mit Text in der Mitte.
pub(crate) fn knopf(id: u32, l: Lage, farbe: u32, s: &str, schrift: u32) {
    feld(id, l, farbe);
    let s = kuerzen(s, ((l.2 - 4) / 8).max(1) as usize);
    text(l.0 + (l.2 - breit(&s)) / 2, l.1 + (l.3 - 16) / 2, &s, schrift);
}

/// Knopf, der an (blau) oder aus (grau) ist.
pub(crate) fn wahl(id: u32, l: Lage, an: bool, s: &str) {
    knopf(id, l, if an { kern::thema::akzent() } else { GRAU }, s, if an { 0xFFFFFF } else { 0 });
}

/// Text im Zeichner (`sys::malen`), Oberkante bei `y`.
fn zt(z: &mut Zeichner<'_>, x: i32, y: i32, s: &str, farbe: u32) {
    kern::glatt::zeichnen(z, Schrift::Text, x, y, s, farbe);
}

/// Eine Farbe des KolibriOS-Skins (0 Leiste, 1 Schrift darauf).
fn systemfarbe(i: usize) -> u32 {
    let mut f = [0u8; 40];
    sys::stil(3, 0, 40, &mut f);
    u32::from_le_bytes([f[4 * i], f[4 * i + 1], f[4 * i + 2], f[4 * i + 3]])
}

// ------------------------------------------------------------ Taskleiste

const START_W: i32 = 120;
const FENSTER_W: i32 = 132;
/// Schmalster Eintrag eines Fensters (Q2.3).
const FENSTER_MIN_W: i32 = 56;
const WLAN_W: i32 = 40;
const AKKU_W: i32 = 62;
/// Höhe der Knöpfe (ab 3).
const LK: i32 = LEISTE_H - 6;

/// Breite des rechten Teils (WLAN, Akku, Tastatur, Uhr).
fn rechts(wlan: bool, akku: bool) -> i32 {
    64 + 48 + if akku { AKKU_W } else { 0 } + if wlan { WLAN_W } else { 0 }
}

/// Breite eines Fenstereintrags bei `anzahl` Fenstern und `frei` Punkten.
fn eintrag_breite(frei: i32, anzahl: usize) -> i32 {
    (frei / anzahl.max(1) as i32).clamp(FENSTER_MIN_W, FENSTER_W)
}

fn rechts_jetzt() -> i32 {
    rechts(crate::leiste::wlan_stand() != 0, crate::konfig::AKKU.load(Relaxed) <= 100)
}

/// Mitte des Fenstereintrags `i` in der Taskleiste.
pub fn fenster_eintrag_mitte(i: usize) -> (i32, i32) {
    let (w, h) = bildschirm();
    let fw = eintrag_breite(w - START_W - rechts_jetzt(), crate::leiste::programmfenster(0).len());
    (START_W + 4 + i as i32 * fw + (fw - 6) / 2, h - LEISTE_H / 2)
}

/// Mitte der WLAN-Anzeige; None ohne WLAN.
pub fn zustand_mitte() -> Option<(i32, i32)> {
    let (w, h) = bildschirm();
    (crate::leiste::wlan_stand() != 0).then(|| (w - rechts_jetzt() + 2 + (WLAN_W - 4) / 2, h - LEISTE_H / 2))
}

/// Taskleiste zeichnen; Rückgabe wie `leiste::zeichnen`. `symbole`: schon
/// verkleinerte Programmsymbole (Index, Bild) im Heap der Leiste.
pub(crate) fn leiste_zeichnen(w: i32, y0: i32, eigen: u32, symbole: &mut Vec<(usize, Rgba)>) -> (Vec<FensterInfo>, Vec<usize>) {
    use crate::leiste::{KNOPF_FENSTER, KNOPF_MEHR, KNOPF_START, KNOPF_TASTATUR, KNOPF_UHR, KNOPF_ZUSTAND};
    const UNSICHTBAR: u32 = 0x4000_0000;
    let bg = systemfarbe(0);
    let tf = systemfarbe(1);
    let ty = (LEISTE_H - 16) / 2;
    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (y0 as u32) << 16 | (LEISTE_H - 1) as u32, 0x01_000000, 0, None);
    rechteck((0, 0, w, LEISTE_H), bg);
    rechteck((0, 0, w, 1), 0xFFFFFF & (bg | 0x303030));
    feld(KNOPF_START, (2, 3, START_W - 3, LK), kern::thema::akzent());
    bild_auf(&symbol(49, 28), 8, 6, |_, _| 0);
    text(40, ty, name(), 0xFFFFFF);
    // Fenster der Programme; schmale Einträge zeigen das Symbol statt langer
    // Titel
    let liste = crate::leiste::programmfenster(eigen);
    crate::leiste::aufraeumen(symbole, |_| false);
    let programme = kern::liste();
    let anw = shell::anwendungen();
    let symbol_von = |pid: u32| {
        let programm = programme.iter().find(|p| p.pid == pid).map(|p| p.name)?;
        anw.iter().find(|a| a.programm == programm).map(|a| a.symbol)
    };
    let akku = crate::konfig::AKKU.load(Relaxed);
    let wlan = crate::leiste::wlan_stand();
    let rechts = rechts(wlan != 0, akku <= 100);
    let fw = eintrag_breite(w - START_W - rechts, liste.len());
    let platz = ((w - START_W - rechts) / fw).max(0) as usize;
    // Z18: passen nicht alle, wird der letzte Platz „+N“
    let sichtbar = if liste.len() > platz { platz.saturating_sub(1) } else { platz };
    for (i, f) in liste.iter().take(sichtbar).enumerate() {
        let x = START_W + 4 + i as i32 * fw;
        // aktiv deutlich heller mit weissem Streifen unten, minimiert mit
        // gedämpfter Schrift
        let c = if f.aktiv { 0x7E93C0 } else if f.minimiert { 0x3E4A63 } else { 0x4E5A75 };
        feld(KNOPF_FENSTER + f.slot as u32, (x, 3, fw - 5, LK), c);
        if f.aktiv {
            rechteck((x + 2, LEISTE_H - 7, fw - 9, 2), 0xFFFFFF);
        }
        let mut tx = x + 6;
        if fw < 80
            && let Some(s) = symbol_von(f.pid)
        {
            // im eigenen Heap, einmal entpackt bleibt es (Review Z26); 1000:
            // andere Grösse als in den übrigen Stilen
            let k = 1000 + s;
            if !symbole.iter().any(|(i, _)| *i == k) {
                symbole.push((k, shell::symbol_eigen(s, 20)));
            }
            if let Some((_, b)) = symbole.iter().find(|(i, _)| *i == k) {
                bild_auf(b, x + 4, (LEISTE_H - 20) / 2, |_, _| 0);
            }
            tx = x + 26;
        }
        // neben dem Symbol nur die ersten Buchstaben, ohne „..“
        let max = ((x + fw - 8 - tx) / 8).max(1) as usize;
        let s = if tx > x + 6 || max < 3 { f.titel.chars().take(max).collect() } else { kuerzen(&f.titel, max) };
        text(tx, ty, &s, if f.minimiert && !f.aktiv { 0xA0A8B8 } else { tf });
    }
    let verdeckt: Vec<usize> = liste.iter().skip(sichtbar).map(|f| f.slot).collect();
    if !verdeckt.is_empty() && platz > 0 {
        let x = START_W + 4 + sichtbar as i32 * fw;
        feld(KNOPF_MEHR, (x, 3, fw - 5, LK), if liste.iter().skip(sichtbar).any(|f| f.aktiv) { 0x7887A6 } else { 0x4E5A75 });
        text(x + 6, ty, &format!("+{}", verdeckt.len()), tf);
    }
    let mut x = w - rechts + 2;
    if wlan != 0 {
        feld(KNOPF_ZUSTAND | UNSICHTBAR, (x, 3, WLAN_W - 3, LK), 0);
        let (verbunden, verbindet, balken) = (wlan & 2 != 0, wlan & 4 != 0, (wlan >> 3 & 7) as i32);
        for i in 0..4 {
            let bh = 6 + i * 4;
            let c = if verbunden && i < balken { 0xFFFFFF } else if verbindet { 0xC8B060 } else { 0x6A7488 };
            rechteck((x + 8 + i * 6, 32 - bh, 4, bh), c);
        }
        if !verbunden && !verbindet {
            // getrennt: kleines rotes Kreuz
            for d in 0..7 {
                rechteck((x + 24 + d, 10 + d, 1, 1), 0xE04040);
                rechteck((x + 30 - d, 10 + d, 1, 1), 0xE04040);
            }
        }
        x += WLAN_W;
    }
    if akku <= 100 {
        let ax = x + 2;
        rechteck((ax, 16, 22, 14), 0xD0D0D0);
        rechteck((ax + 22, 20, 2, 6), 0xD0D0D0);
        rechteck((ax + 1, 17, 20, 12), bg);
        rechteck((ax + 2, 18, (i32::from(akku) * 18 / 100).max(1), 10), if akku < 20 { 0xE04040 } else { 0x60D070 });
        text(ax + 28, ty, &format!("{akku}%"), tf);
        x += AKKU_W;
    }
    feld(KNOPF_TASTATUR, (x, 3, 43, LK), 0x4E5A75);
    bild_auf(&symbol(118, 28), x + 8, 6, |_, _| 0);
    feld(KNOPF_UHR | UNSICHTBAR, (w - 56, 3, 55, LK), 0);
    let zeit = sys::uhrzeit();
    let bcd = |v: u32| (v >> 4) * 10 + (v & 15);
    text(w - 52, ty, &format!("{:02}:{:02}", bcd(zeit & 0xFF), bcd(zeit >> 8 & 0xFF)), tf);
    sys::neuzeichnen(2);
    (liste, verdeckt)
}

// -------------------------------------------------------------- Startmenü

const ZEILE_M: i32 = 44;

/// Netzwerk-Programme im Ordner „Netzwerk...“.
fn ist_netz(programm: &str) -> bool {
    programm == "radio" || crate::startmenue::ist_netz(programm)
}

/// Programme für das Hauptmenü (höchstens 15 Einträge mit den festen) und die,
/// die deshalb in „Mehr Programme“ stehen.
fn hauptmenue(alle: &[Anwendung]) -> (Vec<&Anwendung>, Vec<&Anwendung>) {
    use crate::startmenue::{MENUE_MAX, ist_spiel};
    let mut progs: Vec<&Anwendung> = alle.iter().filter(|a| a.auf_desktop && !ist_spiel(a.programm)).collect();
    // Suchen, System, Ruhezustand; Spiele, Über und Mehr nach Bedarf
    let fest = 3
        + usize::from(alle.iter().any(|a| ist_spiel(a.programm)))
        + usize::from(!progs.iter().any(|a| a.programm == "info"))
        + usize::from(alle.iter().any(|a| !a.auf_desktop && !ist_spiel(a.programm)));
    let platz = MENUE_MAX.saturating_sub(fest).min(progs.len());
    let ueberlauf = progs.split_off(platz);
    (progs, ueberlauf)
}

/// Einträge eines Ordners (Name, Programm, Symbol), im Hauptmenü mit Suche,
/// Ordnern und Ruhezustand.
pub(crate) fn menue_eintraege(ordner: &str) -> Vec<crate::startmenue::Eintrag> {
    use crate::startmenue::ist_spiel;
    let alle = shell::anwendungen();
    let eintrag = |a: &Anwendung| (a.name().to_string(), a.programm, a.symbol);
    let (haupt, ueberlauf) = hauptmenue(&alle);
    let mehr = || alle.iter().filter(|a| !a.auf_desktop && !ist_spiel(a.programm));
    match ordner {
        "mehr" => {
            let mut v: Vec<_> = ueberlauf.iter().map(|a| eintrag(a)).chain(mehr().filter(|a| !ist_netz(a.programm)).map(eintrag)).collect();
            if mehr().any(|a| ist_netz(a.programm)) {
                v.push((t("Network...", "Netzwerk...").into(), "@netz", 33));
            }
            v
        }
        "netz" => mehr().filter(|a| ist_netz(a.programm)).map(eintrag).collect(),
        "spiele" => alle.iter().filter(|a| ist_spiel(a.programm)).map(eintrag).collect(),
        "system" => vec![
            (t("Task manager", "Task-Manager").into(), "taskmanager", 57),
            (t("Screenshot", "Bildschirmfoto").into(), "@screenshot", 70),
            (if sys::eingabe::touchpad() { t("Touchpad mode off", "Touchpad-Modus aus") } else { t("Touchpad mode on", "Touchpad-Modus ein") }.into(), "@touchpad", 54),
            (t("Lock", "Sperren").into(), "@sperren", 132),
            (t("Restart", "Neustart").into(), "@neustart", 12),
        ],
        _ => {
            let mut v = vec![(t("Search...", "Suchen...").to_string(), "@suche", 131)];
            v.extend(haupt.iter().map(|a| eintrag(a)));
            if alle.iter().any(|a| ist_spiel(a.programm)) {
                v.push((t("Games...", "Spiele...").into(), "@spiele", 35));
            }
            if !v.iter().any(|e| e.1 == "info") {
                v.push((format!("{} {}", t("About", "Über"), name()), "info", 113));
            }
            if !ueberlauf.is_empty() || mehr().next().is_some() {
                v.push((t("More programs...", "Mehr Programme...").into(), "@mehr", 2));
            }
            v.push((t("System...", "System...").into(), "@system", 6));
            v.push((t("Sleep", "Ruhezustand").into(), "@ruhe", 76));
            v
        }
    }
}

/// Aufbau des Startmenüs: Zeilen, Spaltenbreite und Lage des Fensters. Bis 6
/// Einträge eine Spalte, bis 10 zwei, darüber drei schmalere.
fn menue_aufbau(n: usize) -> (i32, i32, Lage) {
    let (_, h) = bildschirm();
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let spalten = match n {
        0..=6 => 1,
        7..=10 => 2,
        _ => 3,
    };
    let sw = if spalten == 3 { 210 } else { 230 };
    let zeilen = n.div_ceil(spalten).max(1) as i32;
    let mh = (skin + 5 + zeilen * ZEILE_M + 10).min(h - LEISTE_H);
    (zeilen, sw, (0, h - LEISTE_H - mh, sw * spalten as i32 + 10, mh))
}

/// Fenster des Menüs mit `n` Einträgen auf dem Bildschirm.
pub(crate) fn menue_lage(n: usize) -> Lage {
    menue_aufbau(n).2
}

/// Bildschirm-Mitte des Eintrags `programm` im Ordner `ordner`.
pub fn menue_eintrag_mitte_in(ordner: &str, programm: &str) -> Option<(i32, i32)> {
    let e = menue_eintraege(ordner);
    let i = e.iter().position(|e| e.1 == programm)? as i32;
    let skin = sys::stil(4, 0, 0, &mut []).0 as i32;
    let (zeilen, sw, (_, my, ..)) = menue_aufbau(e.len());
    Some((5 + 2 + i / zeilen * sw + (sw - 5) / 2, my + skin + 2 + i % zeilen * ZEILE_M + (ZEILE_M - 3) / 2))
}

/// Startmenü zeichnen: Fenster mit Titelleiste, weisse Zeilen mit Symbol,
/// Ordner mit Pfeil. Knöpfe: `k_eintrag` + Stelle.
pub(crate) fn menue_zeichnen(eintraege: &[crate::startmenue::Eintrag], k_eintrag: u32) {
    let (zeilen, sw, (_, my, mw, mh)) = menue_aufbau(eintraege.len());
    sys::neuzeichnen(1);
    sys::fenster((mw - 1) as u32, (my as u32) << 16 | (mh - 1) as u32, 0x33 << 24 | HELL, 0, Some(name()));
    for (i, (name, p, s)) in eintraege.iter().enumerate() {
        let (x, y) = (2 + i as i32 / zeilen * sw, 2 + i as i32 % zeilen * ZEILE_M);
        feld(k_eintrag + i as u32, (x, y, sw - 4, ZEILE_M - 2), HELL);
        z_programm(*s, 32, x + 6 + 16, y + ZEILE_M / 2 - 1);
        text(x + 46, y + (ZEILE_M - 16) / 2 - 1, &kuerzen(name, ((sw - 54) / 8) as usize), 0x101010);
        if matches!(*p, "@spiele" | "@mehr" | "@system" | "@netz") {
            crate::pfeil_rechts(x + sw - 18, y + (ZEILE_M - 3) / 2, 0x707070);
        }
    }
    sys::neuzeichnen(2);
}

/// Programmsymbol in der eingestellten Darstellung, Mitte bei (cx, cy).
fn z_programm(i: usize, g: i32, cx: i32, cy: i32) {
    let b = crate::symbole::holen(i, g);
    sys::malen(|z| crate::symbole::zeichnen(z, &b, cx, cy, g, None, (0, 0), true));
}

// ------------------------------------------------------------ Schreibtisch

/// Symbol und Beschriftung (weiss mit Schatten) in einer Zelle des Desktops.
pub(crate) fn zelle_zeichnen(z: &mut Zeichner<'_>, b: &Rgba, name: &str, (x, y, zw, _): Lage) {
    crate::symbole::zeichnen(z, b, x + zw / 2, y + 4 + 24, 48, None, (0, 0), false);
    // höchstens 13 Zeichen („Einstellungen“)
    let ende = name.char_indices().nth(13).map_or(name.len(), |(i, _)| i);
    let name = &name[..ende];
    let tx = x + (zw - breit(name)) / 2;
    zt(z, tx + 1, y + 57, name, 0x101010);
    zt(z, tx, y + 56, name, 0xFFFFFF);
}

/// Modus „Anordnen“: leere Zellen gestrichelt, Teile gerahmt, das gezogene
/// hell hinterlegt.
pub(crate) fn raster_zeichnen(z: &mut Zeichner<'_>, a: &crate::anordnung::Anordnung, gezogen: Option<usize>) {
    use crate::anordnung::{SPALTEN, Teil, ZEILEN, rechteck};
    let f = zu565(0xC8D4E8);
    for (c, r) in (0..SPALTEN).flat_map(|c| (0..ZEILEN).map(move |r| (c, r))).filter(|&(c, r)| a.bei(c, r).is_none()) {
        let (x, y, cw, ch) = rechteck(Teil::App(""), c, r);
        for d in (0..cw - 8).step_by(8) {
            z.fuellen565(x + 4 + d, y + 2, 4, 1, f);
            z.fuellen565(x + 4 + d, y + ch - 3, 4, 1, f);
        }
        for d in (0..ch - 8).step_by(8) {
            z.fuellen565(x + 2, y + 4 + d, 1, 4, f);
            z.fuellen565(x + cw - 3, y + 4 + d, 1, 4, f);
        }
    }
    for (i, &(t, c, r)) in a.teile.iter().enumerate() {
        let (x, y, cw, ch) = rechteck(t, c, r);
        let zieht = Some(i) == gezogen;
        if zieht {
            z.schleier(x + 2, y + 2, cw - 4, ch - 4, 0xFFFFFF, 14);
        }
        rahmen(z, (x + 2, y + 2, cw - 4, ch - 4), if zieht { 0xFFFFFF } else { 0xA8B8D0 });
    }
}

fn rahmen(z: &mut Zeichner<'_>, (x, y, w, h): Lage, farbe: u32) {
    let c = zu565(farbe);
    z.fuellen565(x, y, w, 1, c);
    z.fuellen565(x, y + h - 1, w, 1, c);
    z.fuellen565(x, y, 1, h, c);
    z.fuellen565(x + w - 1, y, 1, h, c);
}

/// Hinweis unten im Modus „Anordnen“.
pub(crate) fn anordnen_hinweis(z: &mut Zeichner<'_>, w: i32, h: i32) {
    let y = h - LEISTE_H - 24;
    z.fuellen565(0, y, w, 24, zu565(0x1C2838));
    z.fuellen565(0, y, w, 1, zu565(0x6F8FC0));
    let s = t("Drag to move  -  tap to finish", "Ziehen: verschieben  -  Tippen: fertig");
    zt(z, (w - breit(s)) / 2, y + 4, s, 0xFFFFFF);
}

/// Breite einer Widget-Kachel.
pub const WIDGET_W: i32 = 180;

/// Widget als dunkle Kachel mit Rahmen; `l` = Lage im Zeichner.
pub(crate) fn widget_zeichnen(z: &mut Zeichner<'_>, art: crate::widgets::Kachel, l: Lage, s: &crate::widgets::Stand) {
    use crate::widgets::{Kachel, datum_text};
    const HG: u32 = 0x18243A;
    const BLASS: u32 = 0xB8C8E0;
    const WEISS: u32 = 0xFFFFFF;
    let (x0, y, w, h) = l;
    let zeichen = ((w - 16) / 8) as usize;
    let fl = |z: &mut Zeichner<'_>, x: i32, y: i32, w: i32, h: i32, c: u32| z.fuellen565(x, y, w, h, zu565(c));
    let gross = |z: &mut Zeichner<'_>, stil: Schrift, x: i32, y: i32, s: &str, c: u32| kern::glatt::zeichnen(z, stil, x, y, s, c);
    fl(z, x0, y, w, h, 0x3A5A8A);
    fl(z, x0 + 1, y + 1, w - 2, h - 2, HG);
    match art {
        Kachel::Uhr => {
            let (hm, d, f) = match s.minute {
                Some(l) => (format!("{:02}:{:02}", l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60), datum_text(l), WEISS),
                None => ("--:--".to_string(), t("Clock not set", "Uhr nicht gestellt").to_string(), BLASS),
            };
            gross(z, Schrift::Uhr, x0 + (w - 3 * breit(&hm)) / 2, y + 4, &hm, f);
            let d = kuerzen(&d, zeichen);
            zt(z, x0 + (w - breit(&d)) / 2, y + h - 20, &d, BLASS);
        }
        Kachel::Wetter => match (&s.ort, &s.wetter) {
            (Some(o), Some(wt)) => {
                crate::wetter::z_symbol(z, x0 + 8, y + 16, 40, wt.code);
                gross(z, Schrift::Riesig, x0 + 56, y + 6, &format!("{}°", wt.temp.round() as i64), WEISS);
                zt(z, x0 + 56, y + 38, &kuerzen(o, ((w - 64) / 8) as usize), BLASS);
                if !wt.stand.is_empty() {
                    zt(z, x0 + 56, y + 54, &format!("{} {}", t("As of", "Stand"), wt.stand), BLASS);
                }
            }
            (Some(o), None) => {
                zt(z, x0 + 8, y + 8, &kuerzen(o, zeichen), WEISS);
                zt(z, x0 + 8, y + 30, t("No weather data yet", "Noch keine Daten"), BLASS);
                zt(z, x0 + 8, y + 48, t("(needs Wi-Fi)", "(braucht WLAN)"), BLASS);
            }
            (None, _) => {
                zt(z, x0 + 8, y + 12, t("Weather", "Wetter"), WEISS);
                zt(z, x0 + 8, y + 40, t("Tap: choose place", "Tippen: Ort wählen"), BLASS);
            }
        },
        Kachel::Akku => {
            let y = y + (h - 44).max(0) / 2;
            let p = s.akku.unwrap_or(0);
            fl(z, x0 + 10, y + 10, 44, 24, BLASS);
            fl(z, x0 + 12, y + 12, 40, 20, HG);
            fl(z, x0 + 54, y + 17, 4, 10, BLASS);
            fl(z, x0 + 14, y + 14, (36 * i32::from(p) / 100).max(1), 16, if p < 20 { 0xE04040 } else { 0x60D070 });
            gross(z, Schrift::Riesig, x0 + 68, y + 6, &format!("{p} %"), WEISS);
        }
        // gibt es im alten Stil nicht
        Kachel::Termin | Kachel::Monat | Kachel::Notiz | Kachel::Foto | Kachel::Musik => {}
        Kachel::Wecker => {
            let y = y + (h - 36).max(0) / 2;
            let m = s.wecker.unwrap_or(0);
            // Glocke: oben halbrund, unten breiter, Klöppel
            for i in 0..18i32 {
                let halb = if i < 8 { ((64 - (8 - i) * (8 - i)) as f32).sqrt() as i32 } else { 8 + (i - 8) / 3 };
                fl(z, x0 + 24 - halb, y + 6 + i, 2 * halb + 1, 1, BLASS);
            }
            fl(z, x0 + 21, y + 26, 7, 4, BLASS);
            zt(z, x0 + 44, y + 10, &format!("{} {:02}:{:02}", t("Alarm", "Wecker"), m / 60, m % 60), WEISS);
        }
    }
}

// ----------------------------------------------------- Meldung, Info, Start

/// Startbild.
pub(crate) fn startbild(w: i32, h: i32) {
    rechteck((0, 0, w, h), shell::START_GRUND);
    bild_auf(&symbol(49, 128), (w - 128) / 2, h / 2 - 110, |_, _| 0);
    text_mal((w - 3 * breit(name())) / 2, h / 2 + 30, name(), 0xFFFFFF, 3);
    let unter = format!("{NAME} {VERSION}");
    text((w - breit(&unter)) / 2, h / 2 + 90, &unter, 0x9FB4D0);
}

/// Text einer Meldung auf Zeilen zu höchstens 38 Zeichen umbrechen.
fn meldung_zeilen(inhalt: &str) -> Vec<String> {
    let (_, sh) = bildschirm();
    shell::meldung_zeilen(inhalt, 38 * 8, ((sh - LEISTE_H - 140) / 20).max(1) as usize)
}

/// Lage des Meldungsfensters.
pub(crate) fn meldung_lage(inhalt: &str) -> Lage {
    let (sw, sh) = bildschirm();
    let (w, h) = (400, 140 + meldung_zeilen(inhalt).len() as i32 * 20);
    ((sw - w) / 2, ((sh - LEISTE_H - h) / 2).max(0), w, h)
}

/// Inhalt des Meldungsfensters; OK ist Knopf 2.
pub(crate) fn meldung_zeichnen(inhalt: &str) {
    let zeilen = meldung_zeilen(inhalt);
    bild_auf(&symbol(14, 48), 10, 10, |_, _| 0);
    for (i, z) in zeilen.iter().enumerate() {
        text(70, 14 + i as i32 * 20, z, 0x202020);
    }
    wahl(2, (400 - 130, 28 + zeilen.len() as i32 * 20, 110, 40), true, "OK");
}

/// Lage des Fensters „Über KolibriOS“.
pub(crate) const INFO: Lage = (100, 20, 440, 280);

/// Inhalt von „Über KolibriOS“; OK ist Knopf 2.
pub(crate) fn info_zeichnen(geraet: &str) {
    let zeilen = [
        format!("{NAME} {VERSION}"),
        t("KolibriOS system functions native,", "KolibriOS-Systemfunktionen nativ,").to_string(),
        t("without emulator", "ohne Emulator").to_string(),
        geraet.to_string(),
        format!("{} {}", t("Running programs:", "Laufende Programme:"), kern::liste().len()),
        t("KolibriOS parts: GPL-2.0 (LICENSE)", "KolibriOS-Teile: GPL-2.0 (LICENSE)").to_string(),
        shell::laufzeit_text(sys::zeit_ns() / 1_000_000_000),
    ];
    bild_auf(&symbol(49, 64), 10, 10, |_, _| 0);
    text_mal(90, 18, name(), 0x1A3A6A, 2);
    for (i, z) in zeilen.iter().enumerate() {
        text(90, 58 + i as i32 * 20, z, 0x202020);
    }
    wahl(2, (320, 182, 100, 40), true, "OK");
}

/// Benachrichtigung (`@notify`): helles Feld mit farbigem Quadrat.
pub(crate) fn notiz_zeichnen(zeilen: &[String], titel: bool, symbol: Option<char>, w: i32, h: i32) {
    rechteck((0, 0, w, h), 0x404450);
    rechteck((1, 1, w - 2, h - 2), 0xF8F8F8);
    let tx = if let Some(s) = symbol {
        let (farbe, zeichen) = match s {
            'I' => (0x2A6FD6, "i"),
            'E' => (0xD63A2A, "!"),
            'W' => (0xE89A1C, "!"),
            'O' => (0x2E9E44, "OK"),
            'N' => (0x3A8AC0, "N"),
            'F' => (0xC8A030, "F"),
            'M' => (0x6A5AC8, "@"),
            'D' => (0x2E9E44, "v"),
            'S' => (0x9A4AB0, "S"),
            'C' => (0x6A7080, "C"),
            _ => (0x6A7080, "A"),
        };
        rechteck((12, 12, 32, 32), farbe);
        text(12 + (32 - breit(zeichen)) / 2, 20, zeichen, 0xFFFFFF);
        56
    } else {
        14
    };
    for (i, z) in zeilen.iter().enumerate() {
        let y = 12 + i as i32 * 18;
        text(tx, y, z, 0x202020);
        if i == 0 && titel {
            // fett: ein Punkt versetzt noch einmal
            text(tx + 1, y, z, 0x202020);
        }
    }
}

// ------------------------------------------------------------------ Suche

/// Höhe des Suchfensters: passt über die Bildschirmtastatur, die hier über
/// der Taskleiste liegt.
pub const SUCHE_H: i32 = 360 - LEISTE_H - crate::tastatur::HOEHE;
/// Treffer nebeneinander.
pub const SUCHE_MAX: usize = 5;

/// Lage des Treffers `i` im Suchfenster.
pub fn treffer_lage(i: usize, breite: i32) -> Lage {
    let w = (breite - 8) / SUCHE_MAX as i32;
    (4 + i as i32 * w, 41, w - 4, 34)
}

/// Grund und Schliessen-Knopf der Suche.
pub(crate) fn suche_grund(k_zu: u32, bw: i32) {
    sys::malen(|z| {
        ui::alt_rechteck(z, (0, 0, bw, SUCHE_H), HELL);
        ui::alt_rechteck(z, (0, SUCHE_H - 1, bw, 1), 0x8A8A8A);
    });
    ui::knopf(k_zu, (bw - 124, 3, 116, 34), ui::Art::Normal, t("Close", "Schliessen"));
}

/// Ein Treffer: Symbol (Nummer) und Name nebeneinander.
pub(crate) fn treffer_zeichnen(l: Lage, symbol: usize, name: &str) {
    let b = crate::symbole::holen(symbol, 32);
    sys::malen(|z| {
        ui::alt_knopf(z, l, 0xE4E8EE);
        crate::symbole::zeichnen(z, &b, l.0 + 19, l.1 + 17, 32, None, (0, 0), true);
        ui::z_text(z, l.0 + 38, l.1 + 17, l.2 - 40, Schrift::Text, name, kern::thema::alt(0x101010));
    });
}

// ---------------------------------------------------------- Bildschirmtastatur

/// Grund der Bildschirmtastatur.
pub const TASTATUR_GRUND: u32 = 0x2C3444;

/// Taste zeichnen: normal als Knopf, gedrückt kleiner (87 %) und dunkler.
/// `farbe`: 0 Buchstabe, 1 Funktionstaste, 2 eingeschaltet.
pub(crate) fn taste_zeichnen(id: u32, l: Lage, s: &str, farbe: usize, gedrueckt: bool) {
    let (x, y, w, h) = l;
    let c = [0x5A6478, 0x434C5E, 0x3A7AC0][farbe];
    if gedrueckt {
        rechteck(l, TASTATUR_GRUND);
        let (sw, sh) = (w * 87 / 100, h * 87 / 100);
        // 20 % dunkler
        let k = |s: u32| ((c >> s & 0xFF) * 4 / 5) << s;
        rechteck((x + (w - sw) / 2, y + (h - sh) / 2, sw, sh), k(16) | k(8) | k(0));
    } else {
        feld(id, l, c);
    }
    text(x + (w - breit(s)) / 2, y + (h - 1 - 16) / 2, s, 0xFFFFFF);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hauptmenue_hoechstens_15() {
        let a = |programm, auf_desktop| Anwendung { programm, titel: programm, titel_de: programm, symbol: 0, auf_desktop };
        let mut alle: Vec<Anwendung> = ["info", "a", "b", "c", "d", "e", "f", "g", "h", "browser"].into_iter().map(|p| a(p, true)).collect();
        alle.push(a("appstore", false));
        alle.push(a("@spiel_doom", true));
        // 10 Programme + Suchen, Spiele, Mehr, System, Ruhe = 15: alles passt
        let (h, u) = hauptmenue(&alle);
        assert_eq!((h.len(), u.len()), (10, 0));
        // ein elftes Programm wandert nach „Mehr Programme“
        alle.push(a("malen", true));
        let (h, u) = hauptmenue(&alle);
        assert_eq!((h.len(), u.iter().map(|a| a.programm).collect::<Vec<_>>()), (10, vec!["malen"]));
    }

    /// Jedes Programm steht in genau einem Ordner, und jeder Ordner passt auf
    /// den Bildschirm (höchstens 3 × 5 Einträge).
    #[test]
    fn alles_erreichbar() {
        use crate::startmenue::ist_spiel;
        let alle = crate::anwendungen();
        let (h, u) = hauptmenue(&alle);
        let mehr = |a: &&Anwendung| !a.auf_desktop && !ist_spiel(a.programm);
        for p in &alle {
            let n = usize::from(h.iter().any(|a| a.programm == p.programm)) + usize::from(u.iter().any(|a| a.programm == p.programm)) + usize::from(mehr(&p)) + usize::from(ist_spiel(p.programm));
            assert_eq!(n, 1, "{}", p.programm);
        }
        let ordner = [
            ("mehr", u.len() + 1 + alle.iter().filter(mehr).filter(|a| !ist_netz(a.programm)).count()),
            ("netz", alle.iter().filter(mehr).filter(|a| ist_netz(a.programm)).count()),
            ("spiele", alle.iter().filter(|a| ist_spiel(a.programm)).count()),
        ];
        assert!(ordner.iter().all(|o| o.1 <= 15), "{ordner:?}");
    }

    #[test]
    fn eintraege_werden_schmaler() {
        assert_eq!(eintrag_breite(400, 1), FENSTER_W);
        assert_eq!(eintrag_breite(400, 5), 80);
        assert_eq!(eintrag_breite(400, 50), FENSTER_MIN_W);
    }
}
