//! A6 Taskmanager: laufende Programme mit Fäden und Speicher (Heap des
//! Programms), Summen und freier Systemspeicher; „Programm beenden“ erst
//! wie mit dem × (das Programm sichert noch), dann kooperativ, nach [`WARTE_MS`] zwangsweise – auch Programme, die keine
//! Systemfunktion mehr rufen (Endlosschleife): `kern::zwangsbeenden` hält
//! ihre Tasks an, der Aufräumer gibt Task, Stapel, Heap, Fenster frei.
//!
//! Dazu das Testprogramm `endlostest` (nicht im Menü): Fenster, dann eine
//! Schleife ohne jeden Systemaufruf.

use kern::ordnen::Ordnen;
use crate::ui::{self, Art, Bildlauf, Lage, Schrift};
use kern::sys;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Wartezeit auf das kooperative Ende, danach Zwang.
pub const WARTE_MS: u32 = 2000;

/// Systemspeicher [(frei, gesamt) intern, (frei, gesamt) PSRAM] in Byte.
pub type SpeicherQuelle = fn() -> [(usize, usize); 2];
static SPEICHER: OnceLock<SpeicherQuelle> = OnceLock::new();

/// Quelle des Systemspeichers setzen (Firmware; am PC gibt es keine).
pub fn speicher_quelle_setzen(f: SpeicherQuelle) {
    let _ = SPEICHER.set(f);
}

/// Freier Arbeitsspeicher (PSRAM) in Byte: was das System hat und was für
/// Programme bereitliegt. None ohne Quelle (am PC).
pub fn frei() -> Option<usize> {
    let [_, (system, _)] = SPEICHER.get()?();
    Some(system.saturating_add(kern::bereichspool::stand().map_or(0, |s| s.0)))
}

/// Vollständige Speicherwerte für Programme, die die System- und Poolwerte
/// getrennt anzeigen.
pub fn speicher_status() -> Option<[(usize, usize); 2]> {
    SPEICHER.get().map(|quelle| quelle())
}

// Fenster und Aufbau (Arbeitsbereich-Koordinaten)
pub const FY: i32 = 4;
pub const FH: i32 = 306;
/// Erste Listenzeile, Zeilenhöhe, sichtbare Zeilen.
pub const LISTE_Y: i32 = 22;
pub fn zeile_h() -> i32 {
    if kern::thema::oldschool() { 34 } else { 40 }
}
pub const ZEILEN: usize = 5;
/// Höhe der Liste
const LISTE_H: i32 = 170;
/// Knopf „Programm beenden“ (Arbeitsbereich).
const BEENDEN: Lage = (444, 204, 138, 42);
/// (für Tests: Lage im Fenster)
pub fn beenden_lage() -> Lage {
    let (x, y, b, h) = crate::rechts(BEENDEN);
    (x, y + mehr(), b, h)
}
/// So viel länger ist die Liste auf dem höheren Schirm.
fn mehr() -> i32 {
    crate::hoeher(14)
}
const LISTE_X: i32 = 8;
const LISTE_W: i32 = 530;
/// Spalten im Stil „KolibriOS“: PID, Fäden
const PID_X: i32 = 206;
const FADEN_X: i32 = 258;
/// Speicher als Zahl (linker Rand) im Stil „KolibriOS“
const ALT_ZAHL_X: i32 = 350;
/// Liste der anderen Stile: volle Breite, rollt unter dem Finger.
fn sicht() -> Lage {
    (LISTE_X, LISTE_Y, 594, LISTE_H + mehr())
}
/// Spalten: Name (hinter dem Symbol), PID, Fäden, Balken, Zahl (rechts)
const NAME_X: i32 = 52;
const SPALTE_PID: i32 = 262;
const SPALTE_FADEN: i32 = 316;
const SPALTE_BALKEN: (i32, i32) = (390, 84);
const SPALTE_ZAHL: i32 = 590;
const BILD: i32 = 24;
pub const K_BEENDEN: u32 = 2;
const K_HOCH: u32 = 3;
const K_RUNTER: u32 = 4;
/// Zeilenknöpfe tragen die PID (nicht die Zeilennummer): Ändert sich die
/// Liste zwischen Zeichnen und Antippen, wird trotzdem das gezeigte
/// Programm gewählt.
pub const K_ZEILE: u32 = 0x10_0000;

fn kb(b: usize) -> String {
    b.div_ceil(1024).to_string()
}

fn mb(b: usize) -> String {
    kern::sprache::zahl(b as f64 / (1024.0 * 1024.0), 1)
}

/// Nur für Tests: feste Zeilen statt der laufenden Programme.
pub static TEST_LISTE: Mutex<Vec<kern::ProzessInfo>> = Mutex::new(Vec::new());

/// Programme in Anzeigereihenfolge: Anwendungen vor Systemdiensten („@…“),
/// sonst in Startreihenfolge.
pub fn liste() -> Vec<kern::ProzessInfo> {
    let fest = TEST_LISTE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !fest.is_empty() {
        return fest;
    }
    let mut v = kern::prozess::speicher_liste();
    v.ordnen_je(|p| p.name.starts_with('@'));
    v
}

/// Laufender Beenden-Auftrag (Hilfsfaden).
struct Auftrag {
    pid: u32,
    name: String,
    ergebnis: Arc<AtomicU32>,
}

const LAEUFT: u32 = u32::MAX;
const BLEIBT: u32 = 4;

/// So lange (Zehntelsekunden) darf ein Programm nach dem × noch sichern (der
/// Browser braucht am Board bis 4,7 s) und so lange, bis es den Druck bemerkt.
const SICHERN: u32 = 60;
const BEMERKEN: u32 = 25;
/// So lange (Hundertstel) steht eine Meldung über den Summen.
const LESEN: u32 = 800;

/// Programm beenden (Hilfsfaden): erst schliessen wie mit dem ×, damit nichts
/// Ungespeichertes verloren geht. Bleibt es danach offen, liess sich etwas
/// nicht speichern; erst beim zweiten Mal (`sicher`) zählt das nicht mehr.
#[cfg_attr(target_os = "espidf", optimize(size))]
fn beenden(pid: u32, sicher: bool) -> u32 {
    let da = crate::leiste::programm_schliessen(pid);
    let lebt = || kern::liste().iter().any(|p| p.pid == pid && !p.endet);
    let wartet = || kern::fenster::knopf_wartet(pid);
    let mut i = 0;
    while da && lebt() && i < if wartet() { BEMERKEN } else { SICHERN } {
        sys::warten(10);
        i += 1;
    }
    if da && !sicher && lebt() && !wartet() && sys::fenster_liste().iter().any(|f| f.pid == pid && f.ebene == 0 && !f.minimiert) {
        return BLEIBT;
    }
    match kern::zwangsbeenden(pid, WARTE_MS) {
        kern::Zwang::UnbekanntePid if da => 0,
        z => zwang_zahl(z),
    }
}

fn zwang_zahl(z: kern::Zwang) -> u32 {
    match z {
        kern::Zwang::Beendet => 0,
        kern::Zwang::Angehalten => 1,
        kern::Zwang::Verwaist => 2,
        kern::Zwang::UnbekanntePid => 3,
    }
}

/// Text und ob alles gut ist.
fn status_text(name: &str, z: u32) -> (String, bool) {
    let t = kern::sprache::t;
    let name = crate::in_anfuehrung(name);
    match z {
        LAEUFT => (format!("{} {name}...", t("Ending", "Beende")), true),
        0 => (format!("{name} {}", t("was ended.", "wurde beendet.")), true),
        1 => (format!("{name} {}", t("hung, force-ended.", "hing, zwangsweise beendet.")), true),
        2 => (format!("{name} {}", t("could not be stopped.", "liess sich nicht anhalten.")), false),
        BLEIBT => (format!("{name} {}", t("has unsaved changes. Tap again to end it.", "hat Ungespeichertes. Nochmals tippen beendet.")), false),
        _ => (format!("{name} {}", t("had already ended.", "war schon beendet.")), true),
    }
}

/// Lesbarer Name eines Systemdiensts; Anwendungen heissen wie im Startmenü.
/// Im Stil „KolibriOS“ stehen die Programmnamen da.
pub(crate) fn anzeige(name: &str) -> &str {
    let t = kern::sprache::t;
    if kern::thema::oldschool() {
        return name;
    }
    match name {
        "@icon" => t("Desktop", "Desktop"),
        "@taskbar" | "@leistenmenue" => t("Taskbar", "Taskleiste"),
        "@tastatur" => t("On-screen keyboard", "Bildschirmtastatur"),
        "@menu" | "@menubild" => t("Start menu", "Startmenü"),
        "@notify" | "@meldung" => t("Notifications", "Mitteilungen"),
        "@schnell" => t("Quick settings", "Schnelleinstellungen"),
        "@ordner" => t("Folder", "Ordner"),
        "@insel" | "@inselkarte" => t("Glass island", "Glas-Insel"),
        "@sperre" => t("Lock screen", "Sperrbildschirm"),
        "@uebersicht" => t("App overview", "App-Übersicht"),
        "@fotos" => t("Photo frame", "Bilderrahmen"),
        "@hintergrund" => t("Wallpaper", "Hintergrundbild"),
        "@fotokachel" => t("Photo widget", "Foto-Widget"),
        "@sicherung" => t("Backup", "Sicherung"),
        "@suche" => t("Search", "Suche"),
        "@screenshot" => t("Screenshot", "Bildschirmfoto"),
        "taskmanager" => t("Task manager", "Task-Manager"),
        "ersteinrichtung" => t("Setup", "Einrichtung"),
        _ => crate::shell::anwendungen().iter().find(|a| a.programm == name).map_or(name, |a| a.name()),
    }
}

struct Stand {
    /// Ausgewählte PID.
    auswahl: Option<u32>,
    oben: usize,
    /// Bildlauf der anderen Stile
    lauf: Bildlauf,
    /// Programmsymbole (Index, Bild) und ihr Aussehen
    bilder: (u32, Vec<(usize, kolibri::dekoder::Rgba)>),
    status: Option<(String, bool)>,
    /// seit wann die Meldung steht
    seit: u32,
    auftrag: Option<Auftrag>,
    /// Dieses Programm blieb nach dem × offen ([`BLEIBT`]).
    blieb: u32,
    /// Gezeigter Aufbau (PIDs, Fäden, endet): ändert er sich, wird das
    /// Fenster neu aufgebaut (mit Knöpfen).
    aufbau: Vec<(u32, u32, bool)>,
    /// Gezeigte Zahlen (Speicher je Zeile, Summen): ändern sie sich, werden
    /// nur sie neu gezeichnet – höchstens einmal je Sekunde. Ein ständiger
    /// Neuaufbau nähme die Knöpfe immer wieder kurz weg (Tippen ginge
    /// verloren, Board-Lauf 22.11.).
    werte: Vec<String>,
    werte_zeit: u32,
}

fn aufbau(v: &[kern::ProzessInfo]) -> Vec<(u32, u32, bool)> {
    v.iter().map(|p| (p.pid, p.faeden, p.endet)).collect()
}

fn speicher_text(p: &kern::ProzessInfo) -> String {
    format!("{} / {}", kb(p.heap_belegt), kb(p.heap_groesse))
}

fn speicher_details(p: &kern::ProzessInfo) -> [String; 3] {
    let t = kern::sprache::t;
    let stack_peak = p.stapel_spitze.map_or_else(|| "-".into(), kb);
    [
        format!("{}: {} / {} KB   {}: {} KB   RAM: {} KB",
            t("Arena", "Bereich"), kb(p.heap_belegt), kb(p.heap_groesse),
            t("Peak", "Spitze"), kb(p.heap_spitze), kb(p.ram_belegt())),
        format!("{}: {} / {} KB   {}: {} + {} KB   {}: {} KB",
            t("Stack peak", "Stapel-Spitze"), stack_peak, kb(p.stapel_groesse),
            t("Heap + main", "Heap + Hauptstapel"), kb(p.heap_vorgabe), kb(p.stapel_vorgabe),
            t("Image", "Abbild"), kb(p.abbild_groesse)),
        format!("{}: {} KB   {}: {} KB   {}: {} KB",
            t("Windows", "Fenster"), kb(p.fenster_groesse),
            t("Buffers", "Puffer"), kb(p.bildpuffer_groesse), t("Spill", "Notbelegung"), kb(p.not_belegt)),
    ]
}

/// Die zwei Zeilen unter der Liste.
pub fn summen(v: &[kern::ProzessInfo]) -> [String; 2] {
    let t = kern::sprache::t;
    let belegt: usize = v.iter().map(|p| p.heap_belegt).sum();
    let groesse: usize = v.iter().map(|p| p.heap_groesse).sum();
    let eins = format!(
        "{}: {}   {}: {} / {} MB",
        t("Programs", "Programme"),
        v.len(),
        t("Program memory", "Programmspeicher"),
        mb(belegt),
        mb(groesse)
    );
    let zwei = SPEICHER
        .get()
        .map(|q| {
            let [(i_frei, i_ges), (_, p_ges)] = q();
            // samt Pool der Programme, wie in der Taskleiste
            let p_frei = frei().unwrap_or(0);
            // (die Pixelschrift ist breiter: Sonst fehlte rechts das „MB“)
            let [von, luft] = if kern::thema::oldschool() { ["/", "  "] } else { [" / ", "   "] };
            format!("{}: {}{von}{} KB{luft}PSRAM {}: {}{von}{} MB", t("Free RAM", "Frei RAM"), kb(i_frei), kb(i_ges), t("free", "frei"), mb(p_frei), mb(p_ges))
        })
        .unwrap_or_default();
    [eins, zwei]
}

fn werte(l: &Stand, v: &[kern::ProzessInfo]) -> Vec<String> {
    let mut w: Vec<String> = if kern::thema::oldschool() {
        v.iter().skip(l.oben).take(ZEILEN).map(speicher_text).collect()
    } else {
        v.iter().map(speicher_text).collect()
    };
    w.extend(summen(v));
    if let Some(p) = v.iter().find(|p| Some(p.pid) == l.auswahl) {
        w.extend(speicher_details(p));
    }
    w
}

fn farbe_von(p: &kern::ProzessInfo) -> u32 {
    let f = ui::farben();
    if p.endet {
        f.text3
    } else if p.name.starts_with('@') {
        f.text2
    } else {
        f.text
    }
}

/// Zeile `i` im Stil „KolibriOS“: abwechselnd getönt, Speicher nur als Zahl
/// (der Knopf darüber ist unsichtbar).
fn zeile_zeichnen(l: &Stand, i: usize, p: &kern::ProzessInfo) {
    let y = LISTE_Y + i as i32 * zeile_h();
    let (pid, faeden, speicher) = (p.pid.to_string(), p.faeden.to_string(), speicher_text(p));
    sys::malen(|z| {
        let cy = y + zeile_h() / 2;
        ui::alt_rechteck(
            z,
            (LISTE_X, y, LISTE_W, zeile_h()),
            if l.auswahl == Some(p.pid) {
                0xCFE0F5
            } else if i % 2 == 0 {
                0xFFFFFF
            } else {
                0xEFEFEF
            },
        );
        for (x, b, s) in [
            (LISTE_X + 6, PID_X - LISTE_X - 12, p.anzeigename()),
            (PID_X, 50, &pid),
            (FADEN_X, 50, &faeden),
            (ALT_ZAHL_X, 180, &speicher),
        ] {
            ui::z_text(z, x, cy, b, Schrift::Text, s, farbe_von(p));
        }
    });
}

/// Liste der anderen Stile als Rollfläche.
fn mit_liste<R>(l: &mut Stand, v: &[kern::ProzessInfo], f: impl FnOnce(&ui::Rollbild<'_>, &mut Bildlauf, &mut dyn FnMut(&ui::Teil)) -> R) -> R {
    let l_sicht @ (x, y, b, h) = sicht();
    let r = ui::Rollbild::neu(l_sicht, v.len() as i32 * zeile_h()).zeilen(0, zeile_h()).leiste((x + b - 4, y + 4, 3, h - 8), 0);
    let mut lauf = l.lauf;
    let e = f(&r, &mut lauf, &mut |teil| liste_malen(l, v, teil));
    l.lauf = lauf;
    e
}

/// Der Schatten eines Symbols ist höher als die Zeile; was in die nächste
/// ragt, fehlte beim Rollen, wo ein Streifen mit ihr beginnt.
fn in_zeile(mut b: kolibri::dekoder::Rgba) -> kolibri::dekoder::Rgba {
    let weg = b.h.saturating_sub(kern::mass::display().kante(zeile_h() - 1) as u32).div_ceil(2);
    b.h -= 2 * weg;
    b.px.drain(..(weg * b.w) as usize);
    b.px.truncate((b.h * b.w) as usize);
    b
}

/// Zeilen mit ihren Knöpfen (sie tragen die PID, siehe [`K_ZEILE`]): Symbol,
/// Name, PID, Fäden, Speicher als Balken und Zahl.
fn liste_malen(l: &mut Stand, v: &[kern::ProzessInfo], teil: &ui::Teil) {
    let f = ui::farben();
    let (x, _, b, _) = sicht();
    let aussehen = crate::leiste::aussehen_stand();
    if l.bilder.0 != aussehen {
        l.bilder = (aussehen, Vec::new());
    }
    // (er kann lange offen sein: nicht jedes Programm von früher behalten)
    if l.bilder.1.len() > 24 {
        l.bilder.1.clear();
    }
    for (i, y) in teil.zeilen(v.len(), zeile_h()) {
        let p = &v[i];
        // vor dem Malen: Symbol und Texte (belegen Speicher)
        let bild = (!p.name.starts_with('@')).then(|| crate::leiste::symbol_des(p.name));
        if let Some(b) = bild.filter(|b| !l.bilder.1.iter().any(|(n, _)| n == b)) {
            l.bilder.1.push((b, in_zeile(crate::symbole::ohne_platte(ui::farben(), b, BILD))));
        }
        let bild = bild.and_then(|n| l.bilder.1.iter().find(|(m, _)| *m == n));
        let (pid, faeden, speicher) = (p.pid.to_string(), p.faeden.to_string(), speicher_text(p));
        let (cy, farbe, gewaehlt) = (y + zeile_h() / 2, farbe_von(p), l.auswahl == Some(p.pid));
        sys::malen(|z| {
            if gewaehlt {
                ui::z_auswahl(z, (x, y + 1, b - 8, zeile_h() - 2));
            } else if i + 1 < v.len() && l.auswahl != Some(v[i + 1].pid) {
                ui::z_linie(z, f, NAME_X, y + zeile_h() - 1, SPALTE_ZAHL - NAME_X);
            }
            match bild {
                Some((_, r)) => ui::z_symbol_mitte(z, r, x + 10 + BILD / 2, cy),
                None => ui::z_zeichen(z, x + 10 + BILD / 2, cy, 18, ui::Zeichen::Zahnrad, f.text3),
            }
            ui::z_text(z, NAME_X, cy, SPALTE_PID - NAME_X - 10, if gewaehlt { Schrift::TextFett } else { Schrift::Text }, anzeige(p.anzeigename()), farbe);
            ui::z_text(z, SPALTE_PID, cy, 46, Schrift::Klein, &pid, farbe);
            ui::z_text(z, SPALTE_FADEN, cy, 46, Schrift::Klein, &faeden, farbe);
            let anteil = if p.heap_groesse > 0 { (p.heap_belegt as u64 * 1000 / p.heap_groesse as u64) as i32 } else { 0 };
            ui::z_balken(z, f, (SPALTE_BALKEN.0, cy - 3, SPALTE_BALKEN.1, 6), anteil);
            ui::z_rechts(z, SPALTE_ZAHL, cy, SPALTE_ZAHL - SPALTE_BALKEN.0 - SPALTE_BALKEN.1 - 6, Schrift::Klein, &speicher, farbe);
        });
        teil.ziel(K_ZEILE | p.pid, (x, y, b, zeile_h()));
    }
}

fn summe_y() -> i32 {
    LISTE_Y + LISTE_H + 6 + mehr()
}

fn summen_zeichnen(v: &[kern::ProzessInfo]) {
    let f = ui::farben();
    let [eins, zwei] = summen(v);
    if !kern::thema::oldschool() {
        // auf der Höhe von „Beenden“, eine Zeile oder zwei
        let (x, cy, b) = (LISTE_X + 10, beenden_lage().1 + BEENDEN.3 / 2, beenden_lage().0 - LISTE_X - 20);
        ui::grund((LISTE_X, summe_y(), b + 10, 48));
        let um = if zwei.is_empty() { 0 } else { 9 };
        ui::text(x, cy - um, b, Schrift::Klein, &eins, f.text2);
        ui::text(x, cy + um, b, Schrift::Klein, &zwei, f.text2);
        return;
    }
    ui::grund((LISTE_X, summe_y(), BEENDEN.0 - LISTE_X - 8, 44));
    ui::text(LISTE_X + 12, summe_y() + 13, BEENDEN.0 - 40, Schrift::Klein, &eins, f.text2);
    ui::text(LISTE_X + 12, summe_y() + 31, BEENDEN.0 - 40, Schrift::Klein, &zwei, f.text2);
}

fn details_zeichnen(l: &Stand, v: &[kern::ProzessInfo]) {
    let area = (LISTE_X, 250 + mehr(), sicht().2, 54);
    ui::grund(area);
    if let Some(p) = v.iter().find(|p| Some(p.pid) == l.auswahl) {
        for (i, text) in speicher_details(p).iter().enumerate() {
            ui::text(area.0 + 8, area.1 + 9 + i as i32 * 18, area.2 - 16, Schrift::Klein, text, ui::farben().text2);
        }
    }
}

/// Nur die Zahlen neu (ohne Fensteraufbau, Knöpfe bleiben).
fn werte_zeichnen(l: &mut Stand, v: &[kern::ProzessInfo]) {
    let neu = werte(l, v);
    let alt = core::mem::replace(&mut l.werte, neu);
    l.werte_zeit = sys::zeitzaehler();
    if !kern::thema::oldschool() {
        // (die Summen ändern sich öfter als die Zeilen)
        for i in (0..v.len()).filter(|&i| alt.get(i) != l.werte.get(i)).collect::<Vec<_>>() {
            let y = i as i32 * zeile_h();
            mit_liste(l, v, |r, lauf, malen| r.erneuern(lauf, (y, y + zeile_h()), malen));
        }
    } else {
        for (i, p) in v.iter().skip(l.oben).take(ZEILEN).enumerate() {
            zeile_zeichnen(l, i, p);
        }
    }
    // (an ihrer Stelle steht gerade eine Meldung)
    if l.status.is_none() {
        summen_zeichnen(v);
    }
    details_zeichnen(l, v);
}

/// Ganzes Fenster mit Knöpfen.
fn zeichnen(l: &mut Stand, v: &[kern::ProzessInfo]) {
    let t = kern::sprache::t;
    l.oben = l.oben.min(v.len().saturating_sub(ZEILEN));
    l.aufbau = aufbau(v);
    l.werte = werte(l, v);
    l.werte_zeit = sys::zeitzaehler();
    sys::neuzeichnen(1);
    let (fx, fw) = crate::breites_fenster();
    sys::fenster_fuellend((fx, FY, fw, FH + crate::hoeher(24)), ui::fenstergrund(0xF4F4F4), t("Task manager", "Task-Manager"));
    ui::seite();
    let f = ui::farben();
    let alt = kern::thema::oldschool();
    let spalten = if alt {
        [LISTE_X + 12, PID_X, FADEN_X, ALT_ZAHL_X]
    } else {
        [LISTE_X + 10, SPALTE_PID, SPALTE_FADEN, SPALTE_BALKEN.0]
    };
    sys::malen(|z| {
        for (x, s) in spalten.into_iter().zip([
            t("Program", "Programm"),
            "PID",
            t("Threads", if kern::thema::oldschool() { "Fäden" } else { "Threads" }),
            t("Memory (KB)", "Speicher (KB)"),
        ]) {
            ui::z_text(z, x, 10, 180, Schrift::KleinFett, s, f.text2);
        }
    });
    if !alt {
        mit_liste(l, v, |r, lauf, malen| r.zeichnen(lauf, malen));
    }
    for (i, p) in v.iter().skip(l.oben).take(if alt { ZEILEN } else { 0 }).enumerate() {
        ui::ziel(K_ZEILE | p.pid, (LISTE_X, LISTE_Y + i as i32 * zeile_h(), LISTE_W, zeile_h()));
        zeile_zeichnen(l, i, p);
    }
    if alt && v.len() > ZEILEN {
        let x = LISTE_X + LISTE_W + 6;
        let h = LISTE_H / 2 - 4;
        ui::knopf_mit(
            K_HOCH,
            (x, LISTE_Y, 40, h),
            if l.oben > 0 { Art::Normal } else { Art::Aus },
            Some(ui::Zeichen::Hoch),
            "",
        );
        ui::knopf_mit(
            K_RUNTER,
            (x, LISTE_Y + h + 8, 40, h),
            if l.oben + ZEILEN < v.len() { Art::Normal } else { Art::Aus },
            Some(ui::Zeichen::Runter),
            "",
        );
    }
    summen_zeichnen(v);
    let aktiv = l.auswahl.is_some() && l.auftrag.is_none();
    let s = t("End program", "Beenden");
    sys::malen(|z| ui::z_knopf(z, f, beenden_lage(), if aktiv { Art::Gefahr } else { Art::Aus }, None, s));
    // auch ohne Auswahl antippbar (sagt, was fehlt)
    ui::ziel(K_BEENDEN, beenden_lage());
    if let Some((s, gut)) = &l.status {
        let b = (LISTE_X, summe_y() + if alt { 4 } else { 9 }, beenden_lage().0 - LISTE_X - 10, 36);
        ui::grund(b);
        ui::meldung(b, s, *gut);
    }
    details_zeichnen(l, v);
    sys::neuzeichnen(2);
}

/// Programm „taskmanager“.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn programm() {
    let eigen = kern::eigene_pid();
    // Neuzeichnen, Tasten, Knöpfe, Maus (Wischen)
    sys::maske(0x27);
    let mut l = Stand {
        auswahl: None,
        oben: 0,
        lauf: Bildlauf::default(),
        bilder: (0, Vec::new()),
        status: None,
        seit: 0,
        auftrag: None,
        blieb: 0,
        aufbau: Vec::new(),
        werte: Vec::new(),
        werte_zeit: 0,
    };
    loop {
        // Zeitüberschreitung 1 s: Liste auffrischen
        let ereignis = sys::warte_ereignis_max(100);
        let mut neu = false;
        match ereignis {
            1 => neu = true,
            6 => {
                if kern::thema::oldschool() {
                    sys::rollen();
                } else {
                    mit_liste(&mut l, &liste(), |r, lauf, malen| r.rollen(lauf, malen));
                }
            }
            3 => {
                let id = sys::knopf_id() >> 8;
                let v = liste();
                match id {
                    1 => return,
                    K_HOCH => {
                        l.oben = l.oben.saturating_sub(ZEILEN - 1);
                        neu = true;
                    }
                    K_RUNTER => {
                        l.oben = (l.oben + ZEILEN - 1).min(v.len().saturating_sub(ZEILEN));
                        neu = true;
                    }
                    K_BEENDEN if l.auftrag.is_none() => {
                        neu = true;
                        match l.auswahl.and_then(|pid| v.iter().find(|p| p.pid == pid)) {
                            None => {
                                l.status = Some((
                                    kern::sprache::t("Tap a program first.", "Erst ein Programm antippen.").into(),
                                    false,
                                ))
                            }
                            Some(p) if Some(p.pid) == eigen => return,
                            Some(p) if p.name.starts_with('@') => {
                                l.status = Some((
                                    kern::sprache::t(
                                        "System services cannot be ended.",
                                        "Systemdienste lassen sich nicht beenden.",
                                    )
                                    .into(),
                                    false,
                                ));
                            }
                            Some(p) => {
                                let (pid, sicher) = (p.pid, l.blieb == p.pid);
                                let ergebnis = Arc::new(AtomicU32::new(LAEUFT));
                                let e2 = ergebnis.clone();
                                sys::debug_text(&format!("Taskmanager: beende \"{}\" (PID {pid})", p.anzeigename()));
                                let r = sys::faden(
                                    16,
                                    Box::new(move || {
                                        e2.store(beenden(pid, sicher), Ordering::Release)
                                    }),
                                );
                                if r < 0 {
                                    ergebnis.store(beenden(pid, sicher), Ordering::Release);
                                }
                                let name = anzeige(p.anzeigename()).to_owned();
                                l.status = Some(status_text(&name, LAEUFT));
                                l.auftrag = Some(Auftrag { pid, name, ergebnis });
                            }
                        }
                    }
                    _ if id & K_ZEILE != 0 => {
                        let pid = id & !K_ZEILE;
                        if v.iter().any(|p| p.pid == pid) {
                            l.auswahl = Some(pid);
                            // eine Meldung zur vorigen Auswahl gilt nicht mehr
                            l.status = None;
                            neu = true;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let jetzt = sys::zeitzaehler();
        if ereignis == 3 || l.auftrag.is_some() || l.status.is_none() {
            l.seit = jetzt;
        } else if jetzt.wrapping_sub(l.seit) > LESEN {
            // („Nochmals tippen“ gilt nur, solange es dasteht)
            (l.status, l.blieb, neu) = (None, 0, true);
        }
        if let Some(a) = &l.auftrag {
            let z = a.ergebnis.load(Ordering::Acquire);
            if z != LAEUFT {
                sys::debug_text(&format!("Taskmanager: \"{}\" Ergebnis {z}", a.name));
                l.status = Some(status_text(&a.name, z));
                l.blieb = if z == BLEIBT { a.pid } else { 0 };
                l.auswahl = Some(l.blieb).filter(|&p| p != 0);
                l.auftrag = None;
                neu = true;
            }
        }
        let v = liste();
        if neu || aufbau(&v) != l.aufbau {
            zeichnen(&mut l, &v);
        } else if sys::zeitzaehler().wrapping_sub(l.werte_zeit) >= 100 && werte(&l, &v) != l.werte {
            werte_zeichnen(&mut l, &v);
        }
    }
}

/// Nur für Tests am PC: lässt die Endlosschleife enden (am PC lassen sich
/// Threads nicht von aussen anhalten). Kein Systemaufruf – am Board nie gesetzt.
pub static ENDLOS_STOPP: AtomicBool = AtomicBool::new(false);

/// Testprogramm „endlostest“: Fenster, dann Endlosschleife ohne
/// Systemaufruf, die ständig im eigenen Heap belegt und freigibt (prüft,
/// dass nie mit gesetzter Heap-Sperre angehalten wird).
pub fn endlostest() {
    sys::pruefe_ereignis();
    sys::neuzeichnen(1);
    sys::fenster(
        150 << 16 | 299,
        120 << 16 | 119,
        0x33 << 24 | ui::fenstergrund(0xF4F4F4),
        0,
        Some(kern::sprache::t("Endless loop", "Endlosschleife")),
    );
    ui::text(
        14,
        20,
        270,
        Schrift::Text,
        kern::sprache::t("Hangs on purpose (no system calls).", "Hängt absichtlich (keine Systemaufrufe)."),
        ui::farben().text,
    );
    sys::neuzeichnen(2);
    sys::debug_text("endlostest: Schleife ohne Systemaufruf beginnt");
    let mut n = 0u32;
    let mut v: Vec<u32> = Vec::new();
    while !ENDLOS_STOPP.load(Ordering::Relaxed) {
        n = core::hint::black_box(n.wrapping_add(1));
        v.push(n);
        if v.len() >= 256 {
            v = core::hint::black_box(Vec::new());
        }
    }
}
