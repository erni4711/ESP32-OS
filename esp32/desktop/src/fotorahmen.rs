//! Z79: Bilderrahmen – Always-on mit wechselnden Fotos von der SD-Karte.
//!
//! Das Sperrbild selbst soll klein und sicher bleiben: Ein eigenes Programm
//! ohne Fenster (`@fotos`) lädt je ein Bild, bringt es auf Bildschirmgrösse
//! und legt es hier ab; dann endet es und gibt seinen Speicher frei. Das
//! Sperrbild zeigt, was hier liegt. Kaputte oder zu grosse Bilder überspringt
//! es; ohne Bilder bleibt die gewöhnliche Always-on-Uhr.
//!
//! Z103: das Foto-Widget auf dem Desktop (`@fotokachel`) macht es genauso, mit
//! einem kleinen Bild alle zehn Minuten.

use kern::ordnen::Ordnen;
use crate::sperre::{ALWAYS_ON, FOTOS, GESPERRT, MODUS, SCHLAEFT, SCHONER, SPERRE_AN};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::grafik::Puffer;
use kern::sys;
use std::sync::Mutex;

/// Ordner mit Bildern, der erste mit Bildern gilt (ohne Karte die eigenen
/// Fotos und Zeichnungen im internen Speicher).
pub const ORDNER: [&str; 8] = ["/sd0/1/ESP32-OS/Fotos", "/sd0/1/Fotos", "/sd0/1/Bilder", "/sd0/1/Pictures", "/sd0/1/DCIM", "/sd0/1/Zeichnungen", "/rd/1/Fotos", "/rd/1/Zeichnungen"];
/// Höchstens so viele Bilder.
const MAX: usize = 5000;
/// Anzeigedauer je Bild (Sekunden).
const DAUER: u32 = 60;
/// So viele Bilder hintereinander versuchen, bevor es aufgibt.
const VERSUCHE: u32 = 8;
/// So viel System-Heap bleibt neben dem Bild frei: Programme (der Wecker!)
/// starten nur mit 512 KB.
const RESERVE: usize = 1024 * 1024;

struct Bild {
    w: usize,
    h: usize,
    px: Vec<u16>,
}

/// Liegt im System-Heap (überlebt `@fotos`).
static BILD: Mutex<Option<Bild>> = Mutex::new(None);
/// Nummer des abgelegten Bilds (0 = keins da); geändert nur unter der Sperre
/// von [`BILD`].
pub static NUMMER: AtomicU32 = AtomicU32::new(0);
static ZAEHLER: AtomicU32 = AtomicU32::new(0);
/// Laufende Nummer des nächsten Bilds im Ordner.
static NAECHSTES: AtomicU32 = AtomicU32::new(0);
/// Wann das nächste geladen wird (Sekunden seit dem Start; 0 = gleich).
static WANN: AtomicU32 = AtomicU32::new(0);

/// Bilderrahmen eingestellt (nur zusammen mit Sperre und Always-on)?
pub fn an() -> bool {
    let alle = SPERRE_AN | ALWAYS_ON | FOTOS;
    MODUS.load(Relaxed) & alle == alle
}

/// (`gif`: Beim Laden kommen alle seine Bilder; dem Rahmen ist das zu viel)
fn ist_bild(name: &str, gif: bool) -> bool {
    !name.starts_with('.') && name.rsplit_once('.').is_some_and(|(_, x)| ["jpg", "jpeg", "png", "bmp", "webp", "gif"][..5 + usize::from(gif)].iter().any(|k| x.eq_ignore_ascii_case(k)))
}

/// Bilder des ersten Ordners, der welche hat (Pfade, nach Namen sortiert),
/// samt seinen Unterordnern: Kameras legen sie in `DCIM/100…` ab.
pub fn bilder() -> Vec<String> {
    for o in ORDNER {
        let mut v: Vec<String> = bilder_in(o, false).into_iter().map(|b| b.1).collect();
        if !v.is_empty() {
            v.ordnen_je(|p| kern::ordnen::namen(p));
            return v;
        }
    }
    Vec::new()
}

/// Bilder in `o` und seinen Unterordnern: (Jahr, Monat, Tag) und Pfad.
pub(crate) fn bilder_in(o: &str, gif: bool) -> Vec<((u16, u8, u8), String)> {
    let mut v = Vec::new();
    let mut ordner = vec![(o.to_string(), 0)];
    while let Some((p, tiefe)) = ordner.pop() {
        for e in crate::dateimanager::lesen(&p).unwrap_or_default() {
            if e.ordner && tiefe == 0 && !e.name.starts_with('.') {
                ordner.push((format!("{p}/{}", e.name), 1));
            } else if !e.ordner && ist_bild(&e.name, gif) && v.len() < MAX {
                let (t, m, j) = e.datum;
                v.push(((j, m, t), format!("{p}/{}", e.name)));
            }
        }
    }
    v
}

/// Gibt es einen der Ordner? (Sonst muss kein Programm starten.)
fn ordner_da() -> bool {
    ORDNER.iter().any(|o| crate::dateimanager::art(o) == Some(true))
}

/// Vom Sperrbild, einmal je Sekunde: zur rechten Zeit das nächste laden.
pub fn takt() {
    // im Ruhezustand ist das Panel aus
    if !an() || !SCHONER.load(Relaxed) || SCHLAEFT.load(Relaxed) {
        return;
    }
    // Nicht um den Minutenwechsel: Laden braucht kurz viel Speicher, und
    // dann klingelt der Wecker. Das erste Bild kommt sofort.
    let t = kern::zeit::unix();
    if WANN.load(Relaxed) != 0 && t >= crate::konfig::UHR_GUELTIG_AB && !(10..50).contains(&t.rem_euclid(60)) {
        return;
    }
    let jetzt = (sys::zeit_ns() / 1_000_000_000) as u32;
    if jetzt >= WANN.load(Relaxed) {
        WANN.store(jetzt + DAUER, Relaxed);
        if !ordner_da() {
            return;
        }
        if let Err(e) = kern::starte_name("@fotos") {
            sys::debug_text(&format!("Bilderrahmen: Start fehlgeschlagen ({e:?})\n"));
        }
    }
}

/// Beim nächsten [`takt`] gleich weiter (Beginn der Anzeige, Tests).
pub fn gleich_weiter() {
    WANN.store(0, Relaxed);
}

/// Bild freigeben (entsperrt).
pub fn freigeben() {
    crate::shell::sperre_vorbereiten(&BILD);
    kern::kern_abschnitt(|| {
        let mut b = BILD.lock().unwrap_or_else(|e| e.into_inner());
        *b = None;
        NUMMER.store(0, Relaxed);
    });
    gleich_weiter();
}

/// Aktuelles Bild als Puffer im Heap des Aufrufers.
pub fn puffer(w: i32, h: i32) -> Option<Puffer> {
    if NUMMER.load(Relaxed) == 0 || !an() {
        return None;
    }
    let mut p = Puffer::fuer_display(w.max(1) as usize, h.max(1) as usize, 0);
    crate::shell::sperre_vorbereiten(&BILD);
    let da = kern::geschuetzt(|| match &*BILD.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(b) if b.w == p.w && b.h == p.h && b.px.len() == p.px.len() => {
            p.px.copy_from_slice(&b.px);
            true
        }
        _ => false,
    });
    da.then_some(p)
}

/// Bild ablegen; false, wenn der System-Heap nicht reicht oder inzwischen
/// entsperrt wurde ([`freigeben`] kommt nach dem Entsperren).
fn ablegen(w: u32, h: u32, px: &[u16]) -> bool {
    crate::shell::sperre_vorbereiten(&BILD);
    kern::kern_abschnitt(|| {
        let mut b = BILD.lock().unwrap_or_else(|e| e.into_inner());
        // das alte zuerst weg: nie zwei Bilder im System-Heap
        *b = None;
        let mut neu = Vec::new();
        if !an() || !GESPERRT.load(Relaxed) || kern::system_frei() < 2 * px.len() + RESERVE || neu.try_reserve_exact(px.len()).is_err() {
            NUMMER.store(0, Relaxed);
            return false;
        }
        neu.extend_from_slice(px);
        *b = Some(Bild { w: w as usize, h: h as usize, px: neu });
        NUMMER.store(ZAEHLER.fetch_add(1, Relaxed).wrapping_add(1).max(1), Relaxed);
        true
    })
}

/// Nächstes ladbares Bild aus `v`, füllend auf `w` × `h` gebracht.
fn naechstes(v: &[String], zaehler: &AtomicU32, w: i32, h: i32) -> Option<(String, Puffer)> {
    for _ in 0..VERSUCHE.min(v.len() as u32) {
        let pfad = &v[zaehler.fetch_add(1, Relaxed) as usize % v.len()];
        match crate::bildbetrachter::laden(pfad) {
            Ok(b) if !b.is_empty() && b[0].w > 0 && b[0].h > 0 => return Some((pfad.clone(), crate::shell::fuellend_puffer(&b[0], w, h))),
            Ok(_) => {}
            Err(f) => sys::debug_text(&format!("Bilderrahmen: {pfad}: {f}\n")),
        }
    }
    None
}

/// Programm „@fotos“ (unsichtbar): nächstes ladbares Bild ablegen.
pub fn programm() {
    let (w, h) = crate::shell::bildschirm();
    if let Some((_, p)) = naechstes(&bilder(), &NAECHSTES, w, h)
        && !ablegen(p.w as u32, p.h as u32, &p.px)
    {
        sys::debug_text("Bilderrahmen: Bild nicht abgelegt (entsperrt oder Speicher knapp)\n");
    }
    sys::ende();
}

/// Grösse des Bilds im Widget (wie das Raster des Desktops es hinlegt).
fn kachel_masse() -> (i32, i32) {
    let l = crate::anordnung::rechteck(crate::anordnung::Teil::Widget(crate::widgets::Kachel::Foto), 0, 0);
    (crate::widgets::BREITE, l.3 - crate::shell::KACHEL_LUFT)
}
/// So lange bleibt ein Foto im Widget (Sekunden).
const KACHEL_DAUER: u32 = 600;

/// Bild des Widgets und seine Datei; beides im System-Heap.
static KACHEL: Mutex<Option<(String, Bild)>> = Mutex::new(None);
/// Nummer des Bilds im Widget (0 = keins).
pub static KACHEL_NUMMER: AtomicU32 = AtomicU32::new(0);
static KACHEL_ZAEHLER: AtomicU32 = AtomicU32::new(0);
static KACHEL_NAECHSTES: AtomicU32 = AtomicU32::new(0);
static KACHEL_WANN: AtomicU32 = AtomicU32::new(0);
/// Vergeblich gesucht: keine (lesbaren) Bilder.
static KACHEL_LEER: AtomicBool = AtomicBool::new(false);
/// Nach so vielen Sekunden wieder nachsehen, wenn nichts zu zeigen war; jedes
/// Mal länger (das Nachsehen startet ein Programm mit viel Speicher).
static KACHEL_PAUSE: AtomicU32 = AtomicU32::new(KACHEL_PAUSE_MIN);
const KACHEL_PAUSE_MIN: u32 = 15;
/// Eingehängte Laufwerke beim letzten Mal: neue Karte, gleich nachsehen.
static KACHEL_KARTEN: AtomicU32 = AtomicU32::new(0);

/// Was das Widget zeigt (Teil von `widgets::Stand`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct KachelStand {
    pub nummer: u32,
    pub leer: bool,
}

impl KachelStand {
    /// Text, solange kein Bild da ist.
    pub fn text(self) -> (&'static str, &'static str) {
        use kern::sprache::t;
        if self.leer {
            (t("No photos yet", "Noch keine Fotos"), t("Put them into “Fotos”", "In den Ordner „Fotos“ legen"))
        } else {
            (t("Photo", "Foto"), t("Loading...", "Lädt..."))
        }
    }
}

pub fn kachel_stand() -> KachelStand {
    KachelStand { nummer: KACHEL_NUMMER.load(Relaxed), leer: KACHEL_LEER.load(Relaxed) }
}

/// Von `@icon`, einmal je Sekunde: zur rechten Zeit das nächste Foto laden,
/// ohne Widget das Bild freigeben.
pub fn kachel_takt(s: &crate::widgets::Stand) {
    if s.an & crate::widgets::Kachel::Foto.bit() == 0 || kern::thema::oldschool() {
        if KACHEL_WANN.swap(0, Relaxed) != 0 {
            kachel_ablegen(None);
        }
        return;
    }
    // gesperrt sieht es niemand
    if GESPERRT.load(Relaxed) {
        return;
    }
    let jetzt = (sys::zeit_ns() / 1_000_000_000) as u32;
    let karten = kern::kern_abschnitt(|| kern::datei::einhaengungen().len()) as u32;
    if KACHEL_KARTEN.swap(karten, Relaxed) != karten {
        KACHEL_WANN.store(0, Relaxed);
        KACHEL_PAUSE.store(KACHEL_PAUSE_MIN, Relaxed);
    }
    if jetzt < KACHEL_WANN.load(Relaxed) {
        return;
    }
    // ohne Ordner öfter nachsehen: vielleicht kommen gerade welche übers WLAN
    KACHEL_WANN.store(jetzt + if ordner_da() { KACHEL_DAUER } else { 15 }, Relaxed);
    if !ordner_da() {
        kachel_ablegen(None);
        return;
    }
    if let Err(e) = kern::starte_name("@fotokachel") {
        // zu wenig Speicher: später nochmals
        KACHEL_WANN.store(jetzt + 60, Relaxed);
        sys::debug_text(&format!("Foto-Widget: Start fehlgeschlagen ({e:?})\n"));
    }
}

/// Beim nächsten [`kachel_takt`] gleich das nächste Foto (Tests).
pub fn kachel_weiter() {
    KACHEL_WANN.store(1, Relaxed);
}

/// Bild des Widgets ersetzen (`None` = keins gefunden bzw. aus). false: Der
/// System-Heap reicht nicht, das Widget ist leer.
fn kachel_ablegen(neu: Option<(&str, &[u16])>) -> bool {
    crate::shell::sperre_vorbereiten(&KACHEL);
    let (w, h) = kachel_masse();
    kern::kern_abschnitt(|| {
        let mut b = KACHEL.lock().unwrap_or_else(|e| e.into_inner());
        // das alte zuerst weg: nie zwei Bilder im System-Heap
        *b = None;
        let mut platz = Vec::new();
        let geht = neu.is_none_or(|(_, px)| kern::system_frei() >= 2 * px.len() + RESERVE && platz.try_reserve_exact(px.len()).is_ok());
        if let Some((p, px)) = neu.filter(|_| geht) {
            platz.extend_from_slice(px);
            *b = Some((p.to_string(), Bild { w: w as usize, h: h as usize, px: platz }));
        }
        KACHEL_NUMMER.store(if b.is_some() { KACHEL_ZAEHLER.fetch_add(1, Relaxed).wrapping_add(1).max(1) } else { 0 }, Relaxed);
        KACHEL_LEER.store(neu.is_none(), Relaxed);
        geht
    })
}

/// Bild des Widgets im Heap des Aufrufers.
pub fn kachel_puffer(w: i32, h: i32) -> Option<Puffer> {
    if KACHEL_NUMMER.load(Relaxed) == 0 || (w, h) != kachel_masse() {
        return None;
    }
    let mut p = Puffer::fuer_display(w as usize, h as usize, 0);
    crate::shell::sperre_vorbereiten(&KACHEL);
    let da = kern::geschuetzt(|| match &*KACHEL.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((_, b)) if b.px.len() == p.px.len() => {
            p.px.copy_from_slice(&b.px);
            true
        }
        _ => false,
    });
    da.then_some(p)
}

/// Datei des gezeigten Fotos (ein Tipp öffnet sie).
pub fn kachel_pfad() -> Option<String> {
    crate::shell::sperre_vorbereiten(&KACHEL);
    kern::geschuetzt(|| KACHEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|b| b.0.clone()))
}

/// Feine helle Kante wie bei den Glaskacheln daneben, oben kräftiger.
fn kante(p: &mut Puffer, r: i32) {
    use kern::grafik::eckendeckung;
    // Gerätepunkte; die Kante bleibt einen Punkt der Oberfläche breit
    let (w, h, r, dick) = (p.gw() as i32, p.gh() as i32, p.mass.laenge(r), p.mass.laenge(1));
    let px = &mut p.px;
    for v in 0..h {
        let staerke = 16 - 9 * v / h;
        for u in 0..w {
            let (dx, dy) = (u.min(w - 1 - u), v.min(h - 1 - v));
            if dx >= r && dy >= dick {
                continue;
            }
            // Deckung aussen ohne die der einen Punkt kleineren Fläche
            let innen = if dx < dick || dy < dick { 0 } else { eckendeckung(dx - dick, dy - dick, r - dick) };
            let a = (eckendeckung(dx, dy, r) as i32 - innen as i32).max(0) * staerke / 32;
            let q = &mut px[(v * w + u) as usize];
            *q = kern::grafik::mischen565(*q, 0xFFFF, a as u32);
        }
    }
}

/// Programm „@fotokachel“ (unsichtbar): nächstes Foto fürs Widget.
pub fn programm_kachel() {
    let v = bilder();
    // nach dem Start nicht immer mit demselben beginnen
    if KACHEL_ZAEHLER.load(Relaxed) == 0 && !v.is_empty() {
        KACHEL_NAECHSTES.store((kern::zeit::unix() / 60).unsigned_abs() as u32 % v.len() as u32, Relaxed);
    }
    let (w, h) = kachel_masse();
    let mut neu = naechstes(&v, &KACHEL_NAECHSTES, w, h);
    if let Some((_, p)) = &mut neu {
        kante(p, crate::widgets::RUND);
    }
    let abgelegt = kachel_ablegen(neu.as_ref().map(|(p, b)| (p.as_str(), b.px.as_slice())));
    if neu.is_some() && abgelegt {
        KACHEL_PAUSE.store(KACHEL_PAUSE_MIN, Relaxed);
    } else {
        let pause = KACHEL_PAUSE.load(Relaxed);
        KACHEL_PAUSE.store((4 * pause).min(KACHEL_DAUER), Relaxed);
        KACHEL_WANN.store((sys::zeit_ns() / 1_000_000_000) as u32 + pause, Relaxed);
    }
    sys::ende();
}
