//! A6 Taskmanager: laufende Programme mit Fäden und Speicher (Heap des
//! Programms), Summen und freier Systemspeicher; „Programm beenden“ erst
//! kooperativ, nach [`WARTE_MS`] zwangsweise – auch Programme, die keine
//! Systemfunktion mehr rufen (Endlosschleife): `kern::zwangsbeenden` hält
//! ihre Tasks an, der Aufräumer gibt Task, Stapel, Heap, Fenster frei.
//!
//! Dazu das Testprogramm `endlostest` (nicht im Menü): Fenster, dann eine
//! Schleife ohne jeden Systemaufruf.

use crate::ui::{self, Art, Bildlauf, Lage, Schrift};
use kern::sys;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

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
pub const FX: i32 = 20;
pub const FY: i32 = 4;
pub const FW: i32 = 600;
pub const FH: i32 = 306;
/// Erste Listenzeile, Zeilenhöhe, sichtbare Zeilen.
pub const LISTE_Y: i32 = 22;
pub const ZEILE_H: i32 = 34;
pub const ZEILEN: usize = 5;
/// Knopf „Programm beenden“ (Arbeitsbereich).
pub const BEENDEN: (i32, i32, i32, i32) = (444, 204, 138, 42);
const LISTE_X: i32 = 8;
const LISTE_W: i32 = 530;
/// Spalten im Stil „KolibriOS“: PID, Fäden
const PID_X: i32 = 206;
const FADEN_X: i32 = 258;
/// Speicher als Zahl (linker Rand) im Stil „KolibriOS“
const ALT_ZAHL_X: i32 = 350;
/// Liste der anderen Stile: volle Breite, rollt unter dem Finger.
const SICHT: Lage = (LISTE_X, LISTE_Y, 574, ZEILEN as i32 * ZEILE_H);
/// Spalten: Name (hinter dem Symbol), PID, Fäden, Balken, Zahl (rechts)
const NAME_X: i32 = 52;
const SPALTE_PID: i32 = 262;
const SPALTE_FADEN: i32 = 316;
const SPALTE_BALKEN: (i32, i32) = (390, 84);
const SPALTE_ZAHL: i32 = 570;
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

/// Programme in Anzeigereihenfolge: Anwendungen vor Systemdiensten („@…“),
/// sonst in Startreihenfolge.
pub fn liste() -> Vec<kern::ProzessInfo> {
    let mut v = kern::prozess::speicher_liste();
    v.sort_by_key(|p| p.name.starts_with('@'));
    v
}

/// Laufender Beenden-Auftrag (Hilfsfaden).
struct Auftrag {
    name: String,
    ergebnis: Arc<AtomicU32>,
}

const LAEUFT: u32 = u32::MAX;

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
    match z {
        LAEUFT => (format!("{} \"{name}\" ...", t("Ending", "Beende")), true),
        0 => (format!("\"{name}\" {}", t("was ended.", "wurde beendet.")), true),
        1 => (format!("\"{name}\" {}", t("hung, force-ended.", "hing, zwangsweise beendet.")), true),
        2 => (format!("\"{name}\" {}", t("could not be stopped.", "liess sich nicht anhalten.")), false),
        _ => (format!("\"{name}\" {}", t("had already ended.", "war schon beendet.")), true),
    }
}

/// Lesbarer Name eines Systemdiensts; Anwendungen heissen wie im Startmenü.
/// Im Stil „KolibriOS“ stehen die Programmnamen da.
fn anzeige(name: &'static str) -> &'static str {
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
        "@fotokachel" => t("Photo widget", "Foto-Widget"),
        "@sicherung" => t("Backup", "Sicherung"),
        "@suche" => t("Search", "Suche"),
        "@screenshot" => t("Screenshot", "Bildschirmfoto"),
        "taskmanager" => t("Task manager", "Task-Manager"),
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
    auftrag: Option<Auftrag>,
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
            format!(
                "{}: {} / {} KB   PSRAM {}: {} / {} MB",
                t("Free RAM", "Frei RAM"),
                kb(i_frei),
                kb(i_ges),
                t("free", "frei"),
                mb(p_frei),
                mb(p_ges)
            )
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
    let y = LISTE_Y + i as i32 * ZEILE_H;
    let (pid, faeden, speicher) = (p.pid.to_string(), p.faeden.to_string(), speicher_text(p));
    sys::malen(|z| {
        let cy = y + ZEILE_H / 2;
        ui::alt_rechteck(
            z,
            (LISTE_X, y, LISTE_W, ZEILE_H),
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

/// Liste der anderen Stile in einem Zug: Symbol, Name, PID, Fäden, Speicher
/// als Balken und Zahl.
fn liste_malen(l: &mut Stand, v: &[kern::ProzessInfo]) {
    let f = ui::farben();
    let inhalt = v.len() as i32 * ZEILE_H;
    l.lauf.setzen(l.lauf.oben, inhalt, SICHT.3);
    let aussehen = crate::leiste::aussehen_stand();
    if l.bilder.0 != aussehen {
        l.bilder = (aussehen, Vec::new());
    }
    // (er kann lange offen sein: nicht jedes Programm von früher behalten)
    if l.bilder.1.len() > 24 {
        l.bilder.1.clear();
    }
    // vor dem Malen: Symbole und Texte (belegen Speicher)
    let zeilen: Vec<_> = l.lauf.zeilen(v.len(), ZEILE_H, SICHT.3).collect();
    let texte: Vec<_> = zeilen
        .iter()
        .map(|&(i, _)| {
            let p = &v[i];
            let bild = (!p.name.starts_with('@')).then(|| crate::leiste::symbol_des(p.name));
            if let Some(b) = bild.filter(|b| !l.bilder.1.iter().any(|(n, _)| n == b)) {
                l.bilder.1.push((b, crate::symbole::ohne_platte(ui::farben(), b, BILD)));
            }
            (bild, p.anzeigename().to_owned(), p.pid.to_string(), p.faeden.to_string(), speicher_text(p))
        })
        .collect();
    let mut kanten = ui::Kanten::neu(SICHT, l.lauf.oben, inhalt);
    let (x, sy, b, h) = SICHT;
    sys::malbereich(Some(SICHT));
    sys::malen(|z| {
        kern::fenster::grund_malen(z, SICHT, kern::thema::Grundart::Grund);
        kanten.z_merken(z);
        for (&(i, y), (bild, name, pid, faeden, speicher)) in zeilen.iter().zip(&texte) {
            let (p, y) = (&v[i], sy + y);
            let (cy, farbe, gewaehlt) = (y + ZEILE_H / 2, farbe_von(p), l.auswahl == Some(p.pid));
            if gewaehlt {
                ui::z_auswahl(z, (x, y + 1, b - 8, ZEILE_H - 2));
            } else if i + 1 < v.len() && l.auswahl != Some(v[i + 1].pid) {
                ui::z_linie(z, f, NAME_X, y + ZEILE_H - 1, SPALTE_ZAHL - NAME_X);
            }
            match bild.and_then(|n| l.bilder.1.iter().find(|(m, _)| *m == n)) {
                Some((_, r)) => ui::z_symbol(z, r, x + 10 + (BILD - r.w as i32) / 2, cy - r.h as i32 / 2),
                None => ui::z_zeichen(z, x + 10 + BILD / 2, cy, 18, ui::Zeichen::Zahnrad, f.text3),
            }
            ui::z_text(
                z,
                NAME_X,
                cy,
                SPALTE_PID - NAME_X - 10,
                if gewaehlt { Schrift::TextFett } else { Schrift::Text },
                name,
                farbe,
            );
            ui::z_text(z, SPALTE_PID, cy, 46, Schrift::Klein, pid, farbe);
            ui::z_text(z, SPALTE_FADEN, cy, 46, Schrift::Klein, faeden, farbe);
            let anteil =
                if p.heap_groesse > 0 { (p.heap_belegt as u64 * 1000 / p.heap_groesse as u64) as i32 } else { 0 };
            ui::z_balken(z, f, (SPALTE_BALKEN.0, cy - 3, SPALTE_BALKEN.1, 6), anteil);
            ui::z_rechts(
                z,
                SPALTE_ZAHL,
                cy,
                SPALTE_ZAHL - SPALTE_BALKEN.0 - SPALTE_BALKEN.1 - 6,
                Schrift::Klein,
                speicher,
                farbe,
            );
        }
        kanten.z_malen(z);
        ui::z_bildlauf(z, f, (x + b - 4, sy + 4, 3, h - 8), inhalt, h, l.lauf.oben);
    });
    sys::malbereich(None);
}

/// Knöpfe der Zeilen (tragen die PID, siehe [`K_ZEILE`]).
fn zeilen_ziele(l: &Stand, v: &[kern::ProzessInfo]) {
    for (i, y) in l.lauf.zeilen(v.len(), ZEILE_H, SICHT.3) {
        ui::ziel_in(K_ZEILE | v[i].pid, (SICHT.0, SICHT.1 + y, SICHT.2, ZEILE_H), SICHT);
    }
}

/// Die Liste ist gerollt: nur sie neu, mit ihren Knöpfen.
fn rollen_zeichnen(l: &mut Stand, v: &[kern::ProzessInfo]) {
    // (12.1 nähme auch die Knöpfe der Titelleiste und „Beenden“ weg)
    sys::neuzeichnen(3);
    sys::knoepfe_weg(SICHT);
    liste_malen(l, v);
    sys::malbereich(Some(SICHT));
    zeilen_ziele(l, v);
    sys::malbereich(None);
    sys::neuzeichnen(2);
}

const SUMME_Y: i32 = LISTE_Y + ZEILEN as i32 * ZEILE_H + 6;

fn summen_zeichnen(v: &[kern::ProzessInfo]) {
    let f = ui::farben();
    let [eins, zwei] = summen(v);
    ui::grund((LISTE_X, SUMME_Y, BEENDEN.0 - LISTE_X - 8, 44));
    ui::text(LISTE_X + 12, SUMME_Y + 13, BEENDEN.0 - 40, Schrift::Klein, &eins, f.text2);
    ui::text(LISTE_X + 12, SUMME_Y + 31, BEENDEN.0 - 40, Schrift::Klein, &zwei, f.text2);
}

fn details_zeichnen(l: &Stand, v: &[kern::ProzessInfo]) {
    let area = (LISTE_X, 250, SICHT.2, 54);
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
    let zeilen = v.len().min(neu.len());
    let liste = l.werte.get(..zeilen) != neu.get(..zeilen);
    l.werte = neu;
    l.werte_zeit = sys::zeitzaehler();
    if !kern::thema::oldschool() {
        // (die Summen ändern sich öfter als die sichtbaren Zeilen)
        if liste {
            liste_malen(l, v);
        }
    } else {
        for (i, p) in v.iter().skip(l.oben).take(ZEILEN).enumerate() {
            zeile_zeichnen(l, i, p);
        }
    }
    summen_zeichnen(v);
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
    sys::fenster_fuellend((FX, FY, FW, FH), ui::fenstergrund(0xF4F4F4), t("Task manager", "Task-Manager"));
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
            t("Threads", "Fäden"),
            t("Memory (KB)", "Speicher (KB)"),
        ]) {
            ui::z_text(z, x, 10, 180, Schrift::KleinFett, s, f.text2);
        }
    });
    if !alt {
        liste_malen(l, v);
        zeilen_ziele(l, v);
    }
    for (i, p) in v.iter().skip(l.oben).take(if alt { ZEILEN } else { 0 }).enumerate() {
        ui::ziel(K_ZEILE | p.pid, (LISTE_X, LISTE_Y + i as i32 * ZEILE_H, LISTE_W, ZEILE_H));
        zeile_zeichnen(l, i, p);
    }
    if alt && v.len() > ZEILEN {
        let x = LISTE_X + LISTE_W + 6;
        let h = ZEILEN as i32 * ZEILE_H / 2 - 4;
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
    sys::malen(|z| ui::z_knopf(z, f, BEENDEN, if aktiv { Art::Gefahr } else { Art::Aus }, None, s));
    // auch ohne Auswahl antippbar (sagt, was fehlt)
    ui::ziel(K_BEENDEN, BEENDEN);
    if let Some((s, gut)) = &l.status {
        let b = (LISTE_X, SUMME_Y + 4, BEENDEN.0 - LISTE_X - 10, 36);
        ui::grund(b);
        ui::meldung(b, s, *gut);
    }
    details_zeichnen(l, v);
    sys::neuzeichnen(2);
}

/// Programm „taskmanager“.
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
        auftrag: None,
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
                let s = sys::rollen().1;
                let v = liste();
                if s != 0 && !kern::thema::oldschool() && l.lauf.schieben(s, v.len() as i32 * ZEILE_H, SICHT.3) {
                    rollen_zeichnen(&mut l, &v);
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
                                let pid = p.pid;
                                let ergebnis = Arc::new(AtomicU32::new(LAEUFT));
                                let e2 = ergebnis.clone();
                                sys::debug_text(&format!("Taskmanager: beende \"{}\" (PID {pid})", p.anzeigename()));
                                let r = sys::faden(
                                    16,
                                    Box::new(move || {
                                        e2.store(zwang_zahl(kern::zwangsbeenden(pid, WARTE_MS)), Ordering::Release)
                                    }),
                                );
                                if r < 0 {
                                    ergebnis.store(zwang_zahl(kern::zwangsbeenden(pid, WARTE_MS)), Ordering::Release);
                                }
                                let name = p.anzeigename().to_owned();
                                l.status = Some(status_text(&name, LAEUFT));
                                l.auftrag = Some(Auftrag { name, ergebnis });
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
        if let Some(a) = &l.auftrag {
            let z = a.ergebnis.load(Ordering::Acquire);
            if z != LAEUFT {
                sys::debug_text(&format!("Taskmanager: \"{}\" Ergebnis {z}", a.name));
                l.status = Some(status_text(&a.name, z));
                l.auftrag = None;
                l.auswahl = None;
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
