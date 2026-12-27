//! Z51: Sperrbildschirm mit Always-on-Anzeige und PIN.
//!
//! Ist die Sperre an (Einstellungen → Energie), legt sich beim Abschalten
//! des Bildschirms (Schoner der Firmware) das Programm `@sperre` über alles.
//! Mit „Always-on“ bleibt das Licht stark gedimmt an und zeigt Uhr, Datum,
//! Akku und Wecker auf Schwarz; die Uhr wandert jede Minute ein Stück (das
//! Bild steht nicht stundenlang still). Die erste Berührung weckt nur (die
//! Firmware gibt sie nicht weiter), dann entsperrt ein Wisch oder der Knopf
//! „Entsperren“ – mit PIN über ein Ziffernfeld. Die PIN steht nur als
//! Prüfsumme in der Konfiguration; sie schützt vor neugierigen Fingern,
//! nicht vor jemandem, der die Speicherkarte oder den Flash ausliest.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
use kern::sprache::t;
use crate::ui::{self, Lage, Schrift, Zeichen};
use crate::uhrstile;
use kern::glas::{Kulisse, Material};
use kern::grafik::{Puffer, Zeichner};
use kern::sys;

/// Einstellungen: Bit 0 = Sperrbildschirm, Bit 1 = Always-on.
pub static MODUS: AtomicU8 = AtomicU8::new(0);
pub const SPERRE_AN: u8 = 1;
pub const ALWAYS_ON: u8 = 2;
/// Z79: Always-on zeigt Fotos statt Schwarz (Bilderrahmen).
pub const FOTOS: u8 = 4;
/// Prüfsumme der PIN (0 = keine PIN).
pub static PIN: AtomicU32 = AtomicU32::new(0);

/// Z67: sperren nach so vielen Sekunden ohne Berührung (wie Windows; der
/// Bildschirm bleibt an). Always-on sperrt ausserdem, wenn der Bildschirm
/// ausginge.
pub static SPERREN_NACH: AtomicU32 = AtomicU32::new(300);

/// Der Sperrbildschirm liegt gerade über allem.
pub static GESPERRT: AtomicBool = AtomicBool::new(false);
/// Die Firmware hat den Bildschirm abgeschaltet bzw. gedimmt (Schoner).
pub static SCHONER: AtomicBool = AtomicBool::new(false);
/// Ruhezustand: das Panel schläft (von der Firmware gesetzt).
pub static SCHLAEFT: AtomicBool = AtomicBool::new(false);

/// Prüfsumme einer PIN (FNV-1a über einen festen Vorsatz und die Ziffern;
/// nie 0).
pub fn pin_pruefsumme(pin: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in "esp32os-pin:".bytes().chain(pin.bytes()) {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// Gültige PIN: 4 bis 8 Ziffern.
pub fn pin_gueltig(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Die Firmware meldet den Schoner (Licht aus/gedimmt bzw. wieder an).
/// Always-on braucht dabei das Sperrbild; sonst gilt die gewählte Zeit
/// ([`leerlauf`]). Das Sperrbild zeichnet sofort neu (Always-on ↔ wach).
pub fn schoner_meldung(an: bool) {
    SCHONER.store(an, Relaxed);
    let m = MODUS.load(Relaxed);
    if an && m & SPERRE_AN != 0 && (m & ALWAYS_ON != 0 || SPERREN_NACH.load(Relaxed) == 0) {
        sperren();
    } else if !an && !GESPERRT.load(Relaxed) {
        crate::notify::UNGESEHEN.store(0, Relaxed);
    }
    kern::fenster::wecken();
}

/// Z67: letzter Sperrversuch nach Leerlauf (Sekunden ohne Eingabe; nur
/// ein Versuch je Leerlauf-Phase, damit ein fehlgeschlagener Start nicht
/// jedes Bild wiederholt wird).
static LEERLAUF_VERSUCH: AtomicU32 = AtomicU32::new(u32::MAX);

/// Z67: die Firmware meldet die Sekunden ohne Eingabe (jedes Bild).
pub fn leerlauf(sekunden: u32) {
    let nach = SPERREN_NACH.load(Relaxed);
    let versuch = LEERLAUF_VERSUCH.load(Relaxed);
    if sekunden < versuch.min(nach) {
        // neue Phase (Eingabe dazwischen): wieder erlauben
        LEERLAUF_VERSUCH.store(u32::MAX, Relaxed);
    }
    if MODUS.load(Relaxed) & SPERRE_AN == 0 || nach == 0 || sekunden < nach || LEERLAUF_VERSUCH.load(Relaxed) != u32::MAX {
        return;
    }
    // GESPERRT allein reicht nicht: endete `@sperre` ohne Entsperren
    // (Absturz), sperrt `sperren()` neu
    if GESPERRT.load(Relaxed) && laeuft() {
        return;
    }
    LEERLAUF_VERSUCH.store(sekunden, Relaxed);
    sys::debug_text(&format!("Sperre: {sekunden} s ohne Berührung – gesperrt"));
    sperren();
}

/// Läuft `@sperre`?
pub(crate) fn laeuft() -> bool {
    kern::liste().iter().any(|p| p.name == "@sperre" && !p.endet)
}

/// Jetzt sperren (auch ohne Schoner, z. B. beim Start mit PIN). Endete
/// `@sperre` ohne Entsperren (z. B. Absturz), gilt die alte Sperre nicht.
pub fn sperren() {
    if GESPERRT.load(Relaxed) && laeuft() {
        return;
    }
    GESPERRT.store(true, Relaxed);
    if let Err(e) = kern::starte_name("@sperre") {
        GESPERRT.store(false, Relaxed);
        sys::debug_text(&format!("Sperre: Start fehlgeschlagen ({e:?})"));
    }
}

/// Beim Start: mit PIN gleich gesperrt (sonst umginge ein Neustart die PIN).
pub fn beim_start() {
    if PIN.load(Relaxed) != 0 && MODUS.load(Relaxed) & SPERRE_AN != 0 {
        sys::debug_text("Sperre: Start mit PIN – gesperrt");
        sperren();
    }
}

/// Helligkeit während des Schoners: Always-on hält das Licht auf Stufe 1,
/// der Bilderrahmen (Z79) auf der halben eingestellten, sonst aus.
pub fn schoner_helligkeit() -> u8 {
    if GESPERRT.load(Relaxed) && crate::fotorahmen::an() && crate::fotorahmen::NUMMER.load(Relaxed) != 0 {
        return crate::konfig::HELLIGKEIT.load(Relaxed).div_ceil(2).max(1);
    }
    u8::from(GESPERRT.load(Relaxed) && MODUS.load(Relaxed) & (SPERRE_AN | ALWAYS_ON) == SPERRE_AN | ALWAYS_ON)
}

/// Always-on hält das Panel wach: kein automatischer Ruhezustand.
pub fn ruhe_erlaubt() -> bool {
    MODUS.load(Relaxed) & (SPERRE_AN | ALWAYS_ON) != SPERRE_AN | ALWAYS_ON
}

/// Versatz der Always-on-Uhr in Minute `m` (wandert in einem Raster, damit
/// nicht dieselben Bildpunkte stundenlang leuchten).
pub fn versatz(m: i64, spiel_x: i32, spiel_y: i32) -> (i32, i32) {
    let m = m.rem_euclid(60) as i32;
    let fx = (m * 37) % 11;
    let fy = (m * 23) % 7;
    (spiel_x.max(0) * fx / 10 - spiel_x.max(0) / 2, spiel_y.max(0) * fy / 6 - spiel_y.max(0) / 2)
}

// ------------------------------------------------------------ @sperre

pub(crate) const K_ENTSPERREN: u32 = 2;
pub(crate) const K_ZIFFER: u32 = 10;
pub(crate) const K_LOESCHEN: u32 = 20;
pub(crate) const K_OK: u32 = 21;
pub(crate) const K_ABBRUCH: u32 = 22;
/// Wecker/Timer klingelt: abstellen, ohne zu entsperren; oder später noch
/// einmal klingeln lassen.
pub(crate) const K_STOPP: u32 = 23;
pub(crate) const K_SCHLUMMERN: u32 = 24;
/// Z87: Tasten für Musik und Radio (voriger, Pause, nächster), ohne zu
/// entsperren.
pub const K_MEDIEN: u32 = 30;
/// Nach so vielen Fehlversuchen 30 s warten.
const MAX_FEHLER: u32 = 5;

/// Lage der Ziffernknöpfe (x, y, w, h): 3 × 4, darüber Titel und Punkte;
/// Zurück links oben.
pub fn ziffer_lage(w: i32, h: i32, id: u32) -> Lage {
    let (kw, kh) = (92, 56);
    let (x0, y0) = ((w - 3 * kw - 2 * 10) / 2, h - 4 * (kh + 8) - 8);
    let feld = |sp: i32, ze: i32| (x0 + sp * (kw + 10), y0 + ze * (kh + 8), kw, kh);
    match id {
        K_LOESCHEN => feld(0, 3),
        K_OK => feld(2, 3),
        K_ABBRUCH => (20, 20, 48, 48),
        id if id == K_ZIFFER => feld(1, 3),
        id => {
            let n = (id - K_ZIFFER - 1) as i32;
            feld(n % 3, n / 3)
        }
    }
}

/// Bildschirm-Mitte eines Knopfs des Sperrbildschirms (für Tests).
pub fn knopf_mitte(id: u32) -> (i32, i32) {
    let (w, h) = crate::shell::bildschirm();
    let (x, y, kw, kh) = match id {
        id if kern::thema::oldschool() => crate::alt::sperrbild::lage(w, h, id),
        K_ENTSPERREN => entsperren_lage(w, h),
        K_STOPP | K_SCHLUMMERN => klingel_lage(w, id),
        id if (K_MEDIEN..K_MEDIEN + 3).contains(&id) => medien_taste(w, (id - K_MEDIEN) as i32),
        id => ziffer_lage(w, h, id),
    };
    (x + kw / 2, y + kh / 2)
}

/// Mitte der Spalte mit Datum, Karte und Knöpfen: neben einer grossen Uhr
/// rechts davon.
fn mitte_x(w: i32) -> i32 {
    if uhrstile::links(uhrstile::gewaehlt()) { w - 200 } else { w / 2 }
}

fn entsperren_lage(w: i32, h: i32) -> Lage {
    (mitte_x(w) - 110, h - 98, 220, 50)
}

/// Stopp und Schlummern nebeneinander, an der Stelle der Zustandskapsel; ein
/// Timer lässt sich nur stoppen.
fn klingel_lage(w: i32, id: u32) -> Lage {
    if !wecker_klingelt() {
        return (mitte_x(w) - 130, 194, 260, 56);
    }
    (mitte_x(w) + if id == K_STOPP { -196 } else { 8 }, 194, 188, 56)
}

/// Karte für Musik und Radio, an der Stelle der Zustandskapsel, und ihre
/// Tasten.
fn medien_lage(w: i32) -> Lage {
    (mitte_x(w) - 190, 190, 380, 60)
}

fn medien_taste(w: i32, i: i32) -> Lage {
    let (x, y, b, h) = medien_lage(w);
    (x + b - 14 - (3 - i) * 46, y + (h - 46) / 2, 46, 46)
}

/// Wecker oder Timer klingelt gerade.
pub(crate) fn klingelt() -> bool {
    crate::uhr::KLINGELN.load(Relaxed) != 0
}

/// Der Wecker klingelt (kein Timer): nur er lässt sich verschieben.
pub(crate) fn wecker_klingelt() -> bool {
    crate::uhr::KLINGELN.load(Relaxed) == 1
}

pub const ENTSPERREN: u32 = K_ENTSPERREN;
pub const STOPP: u32 = K_STOPP;
pub const SCHLUMMERN: u32 = K_SCHLUMMERN;
pub const OK: u32 = K_OK;
pub const LOESCHEN: u32 = K_LOESCHEN;
pub const ZIFFER: u32 = K_ZIFFER;

#[derive(Default)]
pub(crate) struct Zustand {
    /// Eingegebene Ziffern (Some = Ziffernfeld offen).
    pub(crate) pin: Option<String>,
    fehler: u32,
    /// Zeitzähler (1/100 s), bis zu dem nach Fehlversuchen gewartet wird.
    warten_bis: Option<u32>,
    /// so oft kam es schon zur Wartezeit
    gesperrt_mal: u32,
    pub(crate) meldung: Option<&'static str>,
    /// Überschrift des Ziffernfelds (leer: „PIN eingeben“)
    pub(crate) titel: &'static str,
    /// Z80: nächster Termin (Minute, für die er gilt; mit PIN?; Zeile) –
    /// die Datei nur einmal je Minute lesen
    termin: Option<(i64, bool, Option<String>)>,
    /// Offenes Ziffernfeld: Bild und Glas dahinter. Beides neu zu rechnen
    /// dauert am Gerät länger als alles andere zusammen.
    feld: Option<Feld>,
}

struct Feld {
    kulisse: Kulisse,
    /// Welches Bild das ist ([`feld_bild`])
    bild: [u32; 4],
    /// Was ausser den Punkten auf dem Schirm steht; None: nichts mehr
    steht: Option<Feldstand>,
}

/// Wovon das Ziffernfeld ausser den Punkten abhängt.
#[derive(PartialEq)]
struct Feldstand {
    hinweis: Option<String>,
    wartet: bool,
    klingelt: (bool, bool),
    vergessen: bool,
}

/// Woran zu merken ist, dass hinter dem Ziffernfeld ein anderes Bild liegt.
fn feld_bild(w: i32, h: i32) -> [u32; 4] {
    [w as u32, h as u32, crate::fotorahmen::NUMMER.load(Relaxed), kern::glas::DESKTOP_STAND.load(Relaxed)]
}

/// Was es Neues gibt, solange es niemand gesehen hat. Mit PIN nur wie viel.
fn neues_zeile() -> Option<String> {
    let n = crate::notify::UNGESEHEN.load(Relaxed);
    if n == 0 || kern::thema::oldschool() {
        return None;
    }
    if PIN.load(Relaxed) != 0 {
        return Some(if n == 1 { t("1 new notification", "1 neue Mitteilung").into() } else { format!("{n} {}", t("new notifications", "neue Mitteilungen")) });
    }
    let e = crate::notify::verlauf().into_iter().find(|e| !e.eigen)?;
    Some(if e.text.is_empty() { e.titel } else { format!("{}: {}", e.titel, e.text) })
}

/// Z80: Zeile mit dem nächsten Termin, höchstens `zeichen` lang.
fn termin_zeile(z: &mut Zustand, minute: Option<i64>) -> Option<String> {
    let jetzt = minute?.div_euclid(60);
    let geheim = PIN.load(Relaxed) != 0;
    if z.termin.as_ref().is_none_or(|(m, g, _)| (*m, *g) != (jetzt, geheim)) {
        let v = crate::termine::alle();
        z.termin = Some((jetzt, geheim, crate::termine::naechster(&v, jetzt).map(|t| crate::termine::sperrzeile(t, jetzt, geheim))));
    }
    z.termin.as_ref()?.2.clone()
}

/// Z80: Wetter kurz („7° Regen“), wenn das Widget an ist und Werte hat.
pub(crate) fn wetter_kurz(s: &crate::widgets::Stand) -> Option<String> {
    // (ohne gewählten Ort zeigt auch das Widget keins)
    let w = s.wetter.as_ref().filter(|w| s.ort.is_some() && s.an & crate::widgets::Kachel::Wetter.bit() != 0 && w.frisch(s.minute))?;
    Some(format!("{} {}", crate::wetter::temp(w.temp), crate::wetter::art_text(w.code)))
}

/// Teil der Zustandszeile: Zeichen davor (Akku mit Füllstand) und Text.
enum Teil {
    /// Wetter: Code, dunkel am Ort, Text; Z131: mit Symbol
    Wetter(u32, bool, String),
    Akku(u8, String),
    Mit(Zeichen, String),
}

impl Teil {
    fn breite(&self) -> i32 {
        let b = |s: &str| kern::glatt::breite(Schrift::KleinFett, s);
        match self {
            Teil::Wetter(.., s) => 27 + b(s),
            Teil::Akku(_, s) => 34 + b(s),
            Teil::Mit(_, s) => 21 + b(s),
        }
    }
    fn zeichnen(&self, z: &mut Zeichner<'_>, x: i32, cy: i32, farbe: u32) {
        let text = |z: &mut Zeichner<'_>, x: i32, s: &str| {
            ui::z_text(z, x, cy, 400, Schrift::KleinFett, s, farbe);
        };
        match self {
            Teil::Wetter(code, nacht, s) => {
                crate::wetterbild::malen_mit(z, (x - 1, cy - 12, 24), *code, *nacht, None, if farbe == WEISS { &crate::wetter::AUF_BILD } else { &crate::wetter::AUF_DUNKEL });
                text(z, x + 27, s);
            }
            Teil::Akku(p, s) => {
                // auf jedem Grund weiss gezeichnet (Rot nur bei wenig)
                let c = if *p < 20 { 0xFF8A80 } else { farbe };
                ui::z_schleier(z, (x, cy - 6, 25, 12), 4, (c, 90));
                ui::z_schleier(z, (x + 2, cy - 4, (21 * i32::from((*p).min(100)) / 100).max(3), 8), 2, (c, 256));
                ui::z_schleier(z, (x + 26, cy - 2, 2, 4), 1, (c, 160));
                text(z, x + 34, s);
            }
            Teil::Mit(was, s) => {
                ui::z_zeichen(z, x + 8, cy, 16, *was, farbe);
                text(z, x + 21, s);
            }
        }
    }
}

/// Wetter, Akku und Wecker.
fn zustandsteile(s: &crate::widgets::Stand) -> Vec<Teil> {
    let mut v = Vec::new();
    v.extend(wetter_kurz(s).zip(s.wetter.as_ref()).map(|(t, w)| Teil::Wetter(w.code, w.nacht, t)));
    v.extend(s.akku.map(|p| Teil::Akku(p, format!("{p} %"))));
    v.extend(s.wecker_bald().map(|m| Teil::Mit(Zeichen::Glocke, format!("{:02}:{:02}", m / 60, m % 60))));
    v
}

/// Abstand der Teile (mit Trennstrich in der Kapsel).
const TEILE_LUFT: i32 = 26;

fn teile_breite(v: &[Teil], luft: i32) -> i32 {
    (v.iter().map(|t| t.breite() + luft).sum::<i32>() - luft).max(0)
}

fn teile_zeichnen(z: &mut Zeichner<'_>, v: &[Teil], mut x: i32, cy: i32, luft: i32, farbe: u32, striche: bool) {
    for (i, t) in v.iter().enumerate() {
        if i > 0 && striche {
            z.haarschleier(x - luft / 2, cy - 9, 1, 18, farbe, 9);
        }
        t.zeichnen(z, x, cy, farbe);
        x += t.breite() + luft;
    }
}

const WEISS: u32 = 0xFFFFFF;

/// Glas auf dem abgedunkelten Bild: hell getönt, unabhängig vom Design.
fn glas() -> Material {
    Material { ton: WEISS, deckung: 44, randklar: 60, lesbar: 0, ..kern::thema::HELL.leiste }
}

/// Glasfläche; ohne Kulisse (Speicher) oder im Stil ohne Glas ein Schleier.
fn z_flaeche(z: &mut Zeichner<'_>, l: Lage, r: i32, k: Option<&Kulisse>) {
    match k.filter(|_| kern::thema::STIL.load(Relaxed) == kern::thema::GLAS) {
        Some(k) => {
            z.schatten(l.0, l.1, l.2, l.3, r, 9, 3, 9);
            kern::glas::flaeche(z, l, kern::grafik::Ecken::rund(r), &glas(), k, (0, 0));
        }
        None => ui::z_schleier(z, l, r, (WEISS, 56)),
    }
}

/// Uhrzeit gross um die Mitte `cx`, Oberkante der Ziffern bei `y`: aus Glas,
/// im Stil „Schlicht“ weiss, beide mit weichem Schatten.
fn z_grosse_uhr(z: &mut Zeichner<'_>, cx: i32, y: i32, zeit: &str, k: Option<&Kulisse>) {
    let stil = Schrift::Sperre;
    let oben = y - (kern::glatt::grundlinie(stil) - kern::glatt::versal(stil));
    // (ohne Kulisse ist der Speicher knapp: dann auch keine Maske)
    if let Some((k, (b, h, form))) = k.and_then(|k| Some((k, kern::glatt::maske(stil, zeit)?))) {
        let x = cx - kern::mass::display().logisch(b) / 2;
        // weicher Schatten: dieselbe Form versetzt, sehr zart
        let dunkel = kern::grafik::zu565(0x0A1630);
        z.geraet(|z, l| {
            let (x, oben) = (l.x(x), l.y(oben));
            for (d, a) in [(5, 3), (3, 4), (2, 5)] {
                let d = l.l(d);
                for (i, f) in form.iter().enumerate() {
                    if *f > 7 {
                        z.mischen565_bei(x + i as i32 % b, oben + i as i32 / b + d, dunkel, a);
                    }
                }
            }
        });
        if kern::thema::STIL.load(Relaxed) == kern::thema::GLAS {
            let m = Material { ton: WEISS, deckung: 200, randklar: 90, saettigung: 300, rand: 7, brechung: 14, scharf: 200, farbig: 12, licht: 256, glanz: 60, lesbar: 0 };
            return kern::glas::maske(z, (x, oben, b, h), &form, &m, k, (0, 0));
        }
    }
    kern::glatt::zeichnen(z, stil, cx - kern::glatt::breite(stil, zeit) / 2, oben, zeit, WEISS);
}

fn mitte(z: &mut Zeichner<'_>, cx: i32, cy: i32, stil: Schrift, s: &str, farbe: u32) {
    let b = kern::glatt::breite(stil, s).min(600);
    ui::z_text(z, cx - b / 2, cy, 600, stil, s, farbe);
}

/// Bild unter der Sperre: der Hintergrund des Desktops oder ein Foto,
/// abgedunkelt (für die PIN stärker).
fn grund(w: i32, h: i32, foto: Option<Puffer>, stark: bool) -> Puffer {
    let mut p = match (foto, kern::glas::desktop()) {
        (Some(p), _) => p,
        (None, Some(k)) => {
            let (w, h) = (w.max(1), h.max(1));
            // (das Ziffernfeld der Einstellungen: Am Waveshare fehlten ihrem
            // Heap beim zweiten Öffnen 2 KB am Stück, sie stürzten ab)
            let mut p = sys::platz_fuer_glas(w, h).unwrap_or_else(|| Puffer::fuer_display(w as usize, h as usize, 0));
            k.einsetzen(&mut Zeichner::neu(&mut p), (0, 0, w, h), (0, 0));
            p
        }
        // noch kein Desktop (Tests): Bild selbst rechnen
        _ => crate::shell::hintergrund_puffer(&crate::konfig::hintergrund(), crate::konfig::dunkel_soll(), w, h),
    };
    // Wie viel mehr es unten (kleine Schrift) und oben (Datum) braucht, damit
    // weisse Schrift auch über einem hellen Bild lesbar ist
    let mehr = |von: i32, bis: i32| {
        let (mut s, mut n) = (0i64, 0i64);
        for y in (von.max(0)..bis.min(h)).step_by(6) {
            for x in (w / 4..w * 3 / 4).step_by(6) {
                s += i64::from(kern::dunkel::helligkeit(kern::grafik::von565(p.punkt(x, y))));
                n += 1;
            }
        }
        let l = (s / n.max(1)) as i32;
        // was nach dem Schleier noch zu hell ist
        const GENUG: i32 = 90;
        let l = l + (28 - l) * 110 / 256;
        ((l - GENUG) * 256 / l.max(1)).clamp(0, 256)
    };
    let (oben, unten) = (mehr(20, 70), mehr(h - 180, h - 40));
    let (gw, mass) = (p.gw(), p.mass);
    for (gy, zeile) in p.px.chunks_exact_mut(gw.max(1)).enumerate() {
        // Mitte offen, oben und unten kräftiger: dort steht kleine Schrift;
        // gerastert, sonst sieht man die Stufen
        let gy = gy as i32;
        let y = mass.logisch(gy);
        let rand = (110 - y).max(y - (h - 120)).clamp(0, 110);
        let a = if stark { 150 } else { 76 } + rand * 56 / 110;
        // von oben nach unten weich hinüber; fast gegen Schwarz, so bleiben die
        // Farben kräftig
        let t = ((y - 60) * 256 / (h - 240).max(1)).clamp(0, 256);
        let schwarz = oben + (unten - oben) * t / 256;
        for (x, q) in zeile.iter_mut().enumerate() {
            let c = kern::thema::misch(kern::thema::misch(kern::grafik::von565(*q), 0x0A1C46, a), 0x060C1E, schwarz);
            *q = kern::glas::raster565((c >> 16 & 255) as i32, (c >> 8 & 255) as i32, (c & 255) as i32, x as i32, gy);
        }
    }
    p
}

fn zeichnen(z: &mut Zustand) {
    let (w, h) = crate::shell::bildschirm();
    let aod = SCHONER.load(Relaxed);
    let s = crate::widgets::stand();
    let zeit = s.minute.map_or("--:--".to_string(), |l| format!("{:02}:{:02}", l.rem_euclid(86_400) / 3600, l.rem_euclid(3600) / 60));
    let datum = s.minute.map(crate::widgets::datum_text).unwrap_or_default();
    let termin = neues_zeile().or_else(|| termin_zeile(z, s.minute));
    if kern::thema::oldschool() {
        return crate::alt::sperrbild::zeichnen(z, (w, h), aod, &s, &zeit, &datum, termin.as_deref());
    }
    let mut knoepfe: Vec<(u32, Lage)> = Vec::with_capacity(32);
    if z.pin.is_some() && !aod {
        return feld_zeichnen(z, w, h, knoepfe);
    }
    z.feld = None;
    let teile = zustandsteile(&s);
    let foto = crate::fotorahmen::puffer(w, h);
    // Was lange dauert, vor dem Fenster: Dessen altes Bild bleibt so lange
    // ganz stehen
    if aod {
        let mut p;
        match foto {
            Some(f) => {
                p = f;
                foto_uhr(&mut p, w, h, &s, &zeit, &datum, termin.as_deref(), &teile);
            }
            None => {
                p = Puffer::fuer_display(w.max(1) as usize, h.max(1) as usize, 0);
                schwarze_uhr(&mut p, w, h, &s, &datum, termin.as_deref(), &teile);
            }
        }
        fenster_neu(w, h);
        sys::malen(|m| m.puffer(&p, 0, 0));
    } else {
        let datum = kopfzeile(crate::uhr::KLINGELN.load(Relaxed), &datum);
        // Das abgedunkelte Bild ist Grund und Kulisse für das Glas zugleich:
        // nur einmal im Speicher (auf dem Waveshare 1,8 MB)
        let p = grund(w, h, foto, false);
        fenster_neu(w, h);
        sys::malen(|m| m.puffer(&p, 0, 0));
        let k = Kulisse::neu(p, 0, 0, 10);
        sys::malen(|m| wach_zeichnen(m, w, h, k.as_ref(), (&zeit, minute_des_tages(&s)), datum, termin.as_deref(), &teile, &mut knoepfe));
    }
    fenster_fertig(knoepfe);
}

/// Alles zeichnen, auch was schon stehen müsste (Ereignis 1).
fn ganz_neu(z: &mut Zustand) {
    if let Some(f) = z.feld.as_mut() {
        f.steht = None;
    }
    zeichnen(z);
}

fn fenster_neu(w: i32, h: i32) {
    sys::neuzeichnen(1);
    sys::fenster((w - 1) as u32, (h - 1) as u32, 0x41_000000, 0, None);
}

fn fenster_fertig(knoepfe: Vec<(u32, Lage)>) {
    for (id, l) in knoepfe {
        ui::ziel(id, l);
    }
    sys::neuzeichnen(2);
}

/// Das offene Ziffernfeld. Kam nur eine Ziffer dazu oder weg, nur die Punkte:
/// Am Waveshare wären es sonst rund 200 ms von der Berührung bis zum Punkt.
fn feld_zeichnen(z: &mut Zustand, w: i32, h: i32, mut knoepfe: Vec<(u32, Lage)>) {
    let stand = Feldstand { hinweis: hinweis(z), wartet: wartet(z), klingelt: (klingelt(), wecker_klingelt()), vergessen: vergessen(z) };
    let bild = feld_bild(w, h);
    let laenge = z.pin.as_ref().map_or(0, String::len);
    if let Some(f) = z.feld.as_ref().filter(|f| f.bild == bild && stand.hinweis.is_none() && f.steht.as_ref() == Some(&stand)) {
        sys::neuzeichnen(3);
        sys::malen(|m| {
            f.kulisse.einsetzen(m, (w / 2 - 112, 44, 224, 20), (0, 0));
            punkte_zeichnen(m, w / 2, laenge);
        });
        return sys::neuzeichnen(2);
    }
    let mut k = z.feld.take().filter(|f| f.bild == bild).map(|f| f.kulisse);
    let p = k.is_none().then(|| grund(w, h, crate::fotorahmen::puffer(w, h), true));
    fenster_neu(w, h);
    if let Some(p) = p {
        sys::malen(|m| m.puffer(&p, 0, 0));
        k = Kulisse::neu(p, 0, 0, 10);
    } else if let Some(k) = &k {
        sys::malen(|m| k.einsetzen(m, (0, 0, w, h), (0, 0)));
    }
    sys::malen(|m| pin_zeichnen(m, z, w, h, k.as_ref(), &mut knoepfe));
    fenster_fertig(knoepfe);
    z.feld = k.map(|kulisse| Feld { kulisse, bild, steht: Some(stand) });
}

fn minute_des_tages(s: &crate::widgets::Stand) -> Option<u32> {
    s.minute.map(|l| (l.rem_euclid(86_400) / 60) as u32)
}

/// Z79 Bilderrahmen: Uhr klein unten links auf einem Schatten.
#[allow(clippy::too_many_arguments)]
fn foto_uhr(p: &mut Puffer, w: i32, h: i32, s: &crate::widgets::Stand, zeit: &str, datum: &str, termin: Option<&str>, teile: &[Teil]) {
    let (gw, mass) = (p.gw(), p.mass);
    for (gy, zeile) in p.px.chunks_exact_mut(gw.max(1)).enumerate().skip(mass.kante((h - 130).max(0)) as usize) {
        let a = ((mass.logisch(gy as i32) - (h - 130)) * 22 / 130) as u32;
        for q in zeile {
            *q = kern::glas::mischen(*q, 0, a);
        }
    }
    let (dx, dy) = versatz(s.minute.unwrap_or(0) / 60, 16, 8);
    let (x, y) = (26 + dx, h - 62 + dy);
    let mut z = Zeichner::neu(p);
    ui::z_text(&mut z, x - 2, y - 8, 300, Schrift::Uhr, zeit, WEISS);
    ui::z_text(&mut z, x, y + 34, 240, Schrift::KleinFett, datum, 0xE6ECF5);
    let rechts = w - 28 + dx;
    let b = teile_breite(teile, 18);
    teile_zeichnen(&mut z, teile, rechts - b, y + 34, 18, 0xE6ECF5, false);
    if let Some(t) = termin {
        // rechts über der Zustandszeile, höchstens bis zur Uhr
        ui::z_rechts(&mut z, rechts, y + 10, rechts - x - kern::glatt::breite(Schrift::Uhr, zeit) - 24, Schrift::KleinFett, t, 0xE6ECF5);
    }
}

/// Always-on: Grau auf Schwarz, der Block wandert jede Minute.
#[allow(clippy::too_many_arguments)]
fn schwarze_uhr(p: &mut Puffer, w: i32, h: i32, s: &crate::widgets::Stand, datum: &str, termin: Option<&str>, teile: &[Teil]) {
    let uhr = uhrstile::gewaehlt();
    // Höhe der Uhr
    let uh = match uhr {
        uhrstile::KRAEFTIG | uhrstile::SCHLANK => 66,
        uhrstile::WORTE => 150,
        _ => 2 * uhrstile::R_IMMER,
    };
    let block_h = uh + 62 + if termin.is_some() { 24 } else { 0 };
    let (dx, dy) = versatz(s.minute.unwrap_or(0) / 60, w / 3, h - block_h - 60);
    let (cx, y) = (w / 2 + dx, (h - block_h) / 2 + dy);
    let mut z = Zeichner::neu(p);
    uhrstile::zeichnen(&mut z, uhr, (cx, y + uh / 2 - 1), minute_des_tages(s), uhrstile::R_IMMER, uhrstile::Farben { text: 0xA8B0BC, blass: 0x363E4A, akzent: 0x7C8694 });
    mitte(&mut z, cx, y + uh + 24, Schrift::Text, datum, 0x7C8694);
    teile_zeichnen(&mut z, teile, cx - teile_breite(teile, 18) / 2, y + uh + 50, 18, 0x7C8694, false);
    if let Some(t) = termin {
        // darf nicht über den Rand, wenn der Block wandert
        let b = kern::glatt::breite(Schrift::KleinFett, t).min(w - 16);
        ui::z_text(&mut z, (cx - b / 2).clamp(8, (w - b - 8).max(8)), y + uh + 74, w - 16, Schrift::KleinFett, t, 0x7C8694);
    }
}

/// Über der Uhr steht das Datum; klingelt es, steht dort, was.
fn kopfzeile(klingelt: u8, datum: &str) -> &str {
    match klingelt {
        0 => datum,
        1 => t("Alarm", "Wecker"),
        _ => t("Timer done", "Timer abgelaufen"),
    }
}

/// Wach und gesperrt: Datum, grosse Glasziffern, Kapsel mit Termin und
/// Zustand (klingelt der Wecker: Stopp und Schlummern), Entsperren.
#[allow(clippy::too_many_arguments)]
fn wach_zeichnen(z: &mut Zeichner<'_>, w: i32, h: i32, k: Option<&Kulisse>, (zeit, minute): (&str, Option<u32>), datum: &str, termin: Option<&str>, teile: &[Teil], knoepfe: &mut Vec<(u32, Lage)>) {
    let cx = mitte_x(w);
    if uhrstile::links(uhrstile::gewaehlt()) {
        // neben der grossen Uhr: das Datum über Karte und Knopf
        mitte(z, cx, 122, Schrift::Gross, datum, WEISS);
    } else {
        mitte(z, cx, 40, Schrift::Titel, datum, WEISS);
    }
    let uhr = uhrstile::gewaehlt();
    if uhr == uhrstile::KRAEFTIG {
        z_grosse_uhr(z, cx, 66, zeit, k);
    } else {
        let r = uhrstile::R_SPERRE;
        let (ux, uy) = if uhrstile::links(uhr) { (28 + r, h / 2 - 8) } else { (cx, 116) };
        let rund = matches!(uhr, uhrstile::ZEIGER | uhrstile::RING);
        if rund {
            z_flaeche(z, (ux - r, uy - r, 2 * r, 2 * r), r, k);
        }
        let farben = uhrstile::Farben { text: WEISS, blass: 0x9BA7BD, akzent: kern::thema::misch(kern::thema::akzent(), WEISS, 120) };
        match zeit.split_once(':') {
            // zwei Zeilen der grossen Glasziffern
            Some((std, min)) if uhr == uhrstile::GESTAPELT => {
                z_grosse_uhr(z, ux, uy - r, std, k);
                z_grosse_uhr(z, ux, uy + 8, min, k);
            }
            _ => uhrstile::zeichnen(z, uhr, (ux, uy), minute, if rund { r - 10 } else { r }, farben),
        }
    }
    if klingelt() {
        let schlummern = wecker_klingelt().then_some((K_SCHLUMMERN, t("Snooze", "Schlummern")));
        for (id, text) in [(K_STOPP, t("Stop", "Stoppen"))].into_iter().chain(schlummern) {
            let l = klingel_lage(w, id);
            if id == K_STOPP {
                ui::z_schleier(z, l, l.3 / 2, (0xD43F38, 256));
            } else {
                z_flaeche(z, l, l.3 / 2, k);
            }
            ui::z_mitte(z, l.0, l.1 + l.3 / 2, l.2, Schrift::Titel, text, WEISS);
            knoepfe.push((id, l));
        }
    } else if let Some(m) = crate::insel::medien() {
        // Musik oder Radio: Karte mit Tasten, Zustand und Termin nach oben;
        // der Zustand nur, soweit rechts vom Datum Platz ist (Wecker und Akku
        // vor dem Wetter)
        let datum_b = if uhrstile::links(uhr) { 0 } else { kern::glatt::breite(Schrift::Titel, datum) };
        let frei = w - 18 - (cx + datum_b / 2 + 20);
        let weg = (0..teile.len()).find(|&i| teile_breite(&teile[i..], TEILE_LUFT) <= frei).unwrap_or(teile.len());
        let teile = &teile[weg..];
        teile_zeichnen(z, teile, w - 18 - teile_breite(teile, TEILE_LUFT), 24, TEILE_LUFT, WEISS, true);
        if let Some(t) = termin {
            // bis zum Datum in der Mitte bzw. bis zu den Zustandsteilen
            let bis_datum = cx - 20 - kern::glatt::breite(Schrift::Titel, datum) / 2 - 14;
            let bis_teile = w - 18 - teile_breite(teile, TEILE_LUFT) - 20 - 24;
            ui::z_text(z, 20, 24, bis_datum.min(bis_teile), Schrift::KleinFett, t, WEISS);
        }
        let l = medien_lage(w);
        z_flaeche(z, l, 22, k);
        let cy = l.1 + l.3 / 2;
        if m.cover != 0 {
            crate::insel::cover_malen(z, l.0 + 33, cy);
        } else {
            z.scheibe(l.0 + 33, cy, 40, kern::thema::akzent());
            ui::z_zeichen(z, l.0 + 33, cy, 24, if m.art == crate::insel::Art::Radio { Zeichen::Funk } else { Zeichen::Note }, WEISS);
        }
        let platz = l.2 - 64 - 14 - 3 * 46 - 8;
        ui::z_text(z, l.0 + 64, cy - 10, platz, Schrift::TextFett, &m.titel, WEISS);
        ui::z_text(z, l.0 + 64, cy + 10, platz, Schrift::Klein, &m.zeile, 0xDCE4F2);
        for (i, (was, _)) in crate::insel::tasten(&m).iter().enumerate() {
            let t = medien_taste(w, i as i32);
            ui::z_zeichen(z, t.0 + t.2 / 2, cy, 26, *was, WEISS);
            knoepfe.push((K_MEDIEN + i as u32, t));
        }
    } else {
        // eine Kapsel; mit Termin zweizeilig
        let b = teile_breite(teile, TEILE_LUFT).max(termin.map_or(0, |t| kern::glatt::breite(Schrift::TextFett, t))).min(w - 90).min(2 * (w - cx) - 64);
        let hoch = match (termin.is_some(), teile.is_empty()) {
            (true, false) => 62,
            (false, true) => 0,
            _ => 40,
        };
        if hoch > 0 {
            let l = (cx - b / 2 - 24, 192, b + 48, hoch);
            z_flaeche(z, l, if hoch > 40 { 24 } else { 20 }, k);
            if let Some(t) = termin {
                ui::z_mitte(z, cx - b / 2, l.1 + if hoch > 40 { 20 } else { 20 }, b, Schrift::TextFett, t, WEISS);
            }
            teile_zeichnen(z, teile, cx - teile_breite(teile, TEILE_LUFT) / 2, l.1 + hoch - if hoch > 40 { 19 } else { 20 }, TEILE_LUFT, WEISS, true);
        }
    }
    let mit_pin = PIN.load(Relaxed) != 0;
    let a = if mit_pin { t("Unlock with PIN", "Mit PIN entsperren") } else { t("Unlock", "Entsperren") };
    let l = entsperren_lage(w, h);
    z_flaeche(z, l, l.3 / 2, k);
    let tb = kern::glatt::breite(Schrift::TextFett, a);
    let x0 = cx - (tb + 28) / 2;
    ui::z_zeichen(z, x0 + 10, l.1 + l.3 / 2, 20, Zeichen::Schloss, WEISS);
    ui::z_text(z, x0 + 28, l.1 + l.3 / 2, l.2, Schrift::TextFett, a, WEISS);
    knoepfe.push((K_ENTSPERREN, l));
    mitte(z, cx, h - 26, Schrift::Klein, t("or swipe", "oder wischen"), 0xDCE4F2);
    ui::z_schleier(z, (w / 2 - 60, h - 10, 120, 4), 2, (WEISS, 220));
}

/// Ziffernfeld für die PIN.
fn pin_zeichnen(m: &mut Zeichner<'_>, z: &Zustand, w: i32, h: i32, k: Option<&Kulisse>, knoepfe: &mut Vec<(u32, Lage)>) {
    let cx = w / 2;
    let laenge = z.pin.as_ref().map_or(0, String::len);
    mitte(m, cx, 26, Schrift::Titel, z.ueberschrift(), WEISS);
    match hinweis(z) {
        Some(s) => mitte(m, cx, 54, Schrift::KleinFett, &s, 0xFFB0A8),
        None => punkte_zeichnen(m, cx, laenge),
    }
    let wartet = wartet(z);
    let farbe = if wartet { 0x9AA6BC } else { WEISS };
    for n in 0..=9u32 {
        let l = ziffer_lage(w, h, K_ZIFFER + n);
        z_flaeche(m, l, l.3 / 2, k);
        ui::z_mitte(m, l.0, l.1 + l.3 / 2, l.2, Schrift::Gross, &n.to_string(), farbe);
        knoepfe.push((K_ZIFFER + n, l));
    }
    let l = ziffer_lage(w, h, K_LOESCHEN);
    ui::z_zeichen(m, l.0 + l.2 / 2, l.1 + l.3 / 2, 24, Zeichen::Loeschen, WEISS);
    knoepfe.push((K_LOESCHEN, l));
    let l = ziffer_lage(w, h, K_OK);
    ui::z_schleier(m, l, l.3 / 2, (kern::thema::akzent(), if wartet { 110 } else { 256 }));
    ui::z_mitte(m, l.0, l.1 + l.3 / 2, l.2, Schrift::Titel, "OK", farbe);
    knoepfe.push((K_OK, l));
    let l = ziffer_lage(w, h, K_ABBRUCH);
    z_flaeche(m, l, l.3 / 2, k);
    ui::z_zeichen(m, l.0 + l.2 / 2, l.1 + l.3 / 2, 20, Zeichen::Zu, WEISS);
    knoepfe.push((K_ABBRUCH, l));
    // Wecker und Timer müssen auch von hier aus still werden
    let schlummern = wecker_klingelt().then_some((K_SCHLUMMERN, t("Snooze", "Schlummern")));
    for (i, (id, text)) in klingelt().then_some((K_STOPP, t("Stop", "Stoppen"))).into_iter().chain(schlummern).enumerate() {
        let l = (w - 160, 20 + i as i32 * 60, 140, 48);
        if id == K_STOPP {
            ui::z_schleier(m, l, l.3 / 2, (0xD43F38, 256));
        } else {
            z_flaeche(m, l, l.3 / 2, k);
        }
        ui::z_mitte(m, l.0, l.1 + l.3 / 2, l.2, Schrift::TextFett, text, WEISS);
        knoepfe.push((id, l));
    }
    if vergessen(z) {
        for (i, s) in [t("Forgot the PIN?", "PIN vergessen?"), t("Only installing again", "Da hilft nur neu"), t("from a PC helps.", "aufspielen am PC.")].into_iter().enumerate() {
            ui::z_text(m, 20, h - 64 + i as i32 * 18, 145, if i == 0 { Schrift::KleinFett } else { Schrift::Klein }, s, 0xDCE4F2);
        }
    }
}

/// Punkte: gefüllt je Ziffer, blass bis mindestens 4.
fn punkte_zeichnen(m: &mut Zeichner<'_>, cx: i32, laenge: usize) {
    let n = laenge.max(4) as i32;
    for i in 0..n {
        let x = cx - (n - 1) * 13 + i * 26;
        ui::z_schleier(m, (x - 6, 48, 12, 12), 6, (WEISS, if (i as usize) < laenge { 256 } else { 80 }));
    }
}

/// So oft daneben, dass ein Hinweis hilft.
fn vergessen(z: &Zustand) -> bool {
    z.gesperrt_mal > 0
}

impl Zustand {
    pub(crate) fn ueberschrift(&self) -> &'static str {
        if self.titel.is_empty() { t("Enter PIN", "PIN eingeben") } else { self.titel }
    }
}

/// Sekunden, bis nach zu vielen Fehlversuchen wieder etwas geht (0 = jetzt).
fn rest(z: &Zustand) -> u32 {
    if wartet(z) { z.warten_bis.map_or(0, |b| b.wrapping_sub(sys::zeitzaehler()).div_ceil(100)) } else { 0 }
}

/// Zeile unter der Überschrift: warum es nicht weitergeht.
pub(crate) fn hinweis(z: &Zustand) -> Option<String> {
    match rest(z) {
        0 => z.meldung.map(Into::into),
        s => Some(format!("{} {s} s", t("Too many tries, wait", "Zu viele Versuche, noch"))),
    }
}

/// Taste einer Tastatur → Knopf des Ziffernfelds.
fn taste_knopf(k: u32) -> Option<u32> {
    match (k >> 8 & 0xFF) as u8 {
        _ if k & 0xFF == 3 => None,
        z @ b'0'..=b'9' => Some(K_ZIFFER + u32::from(z - b'0')),
        8 => Some(K_LOESCHEN),
        13 => Some(K_OK),
        27 => Some(K_ABBRUCH),
        _ => None,
    }
}

/// Ziffer oder Löschen; false = etwas anderes.
fn ziffernfeld(z: &mut Zustand, id: u32) -> bool {
    let Some(p) = z.pin.as_mut() else { return false };
    match id {
        K_LOESCHEN => _ = p.pop(),
        id if (K_ZIFFER..K_ZIFFER + 10).contains(&id) => {
            if p.len() < 8 {
                p.push(char::from(b'0' + (id - K_ZIFFER) as u8));
            }
        }
        _ => return false,
    }
    z.meldung = None;
    true
}

/// „Stoppen“ und „Schlummern“; false: Es war ein anderer Knopf.
fn wecker_knopf(id: u32) -> bool {
    let schlummert = match id {
        K_STOPP => false,
        K_SCHLUMMERN => crate::uhr::schlummern(),
        _ => return false,
    };
    if !schlummert {
        // (auch, wenn inzwischen der Timer klingelt)
        crate::uhr::KLINGELN.store(0, Relaxed);
    }
    sys::debug_text(if schlummert { "Sperre: Wecker schlummert" } else { "Sperre: Wecker gestoppt" });
    true
}

/// PIN auf dem Ziffernfeld erfragen (Einstellungen); None = abgebrochen.
fn pin_fragen(titel: &'static str, meldung: Option<&'static str>) -> Option<String> {
    crate::dateimanager::im_faden(move || {
        let mut z = Zustand { pin: Some(String::new()), titel, meldung, ..Zustand::default() };
        sys::maske(0xC000_0027);
        let mut erst = true;
        loop {
            let id = match sys::warte_ereignis_max(100) {
                0 if SCHONER.load(Relaxed) || GESPERRT.load(Relaxed) => return None,
                1 => {
                    if core::mem::take(&mut erst) {
                        // wie die Sperre: Nur so bekommt es die Tasten einer
                        // echten Tastatur
                        sys::fensterebene(2, u32::MAX, 2);
                    }
                    ganz_neu(&mut z);
                    continue;
                }
                2 => taste_knopf(sys::taste()),
                3 => Some(sys::knopf_id() >> 8),
                _ => None,
            };
            match id {
                Some(K_ABBRUCH) => return None,
                Some(K_OK) => return z.pin.take(),
                Some(id) if ziffernfeld(&mut z, id) || wecker_knopf(id) => zeichnen(&mut z),
                _ => {}
            }
        }
    })
    .flatten()
}

/// Die jetzige PIN verlangen; zu oft falsch sperrt das Gerät.
pub(crate) fn pin_pruefen() -> bool {
    let soll = PIN.load(Relaxed);
    let mut meldung = None;
    for _ in 0..MAX_FEHLER {
        if soll == 0 {
            return true;
        }
        match pin_fragen(t("Current PIN", "Jetzige PIN"), meldung) {
            Some(p) if pin_pruefsumme(&p) == soll => return true,
            Some(_) => meldung = Some(t("Wrong PIN", "Falsche PIN")),
            None => return false,
        }
    }
    sperren();
    false
}

/// Neue PIN, zweimal eingegeben; None = abgebrochen.
pub(crate) fn pin_waehlen() -> Option<String> {
    let mut meldung = None;
    loop {
        let p = pin_fragen(t("New PIN, 4 to 8 digits", "Neue PIN, 4 bis 8 Ziffern"), meldung)?;
        meldung = Some(if !pin_gueltig(&p) {
            t("At least 4 digits", "Mindestens 4 Ziffern")
        } else if pin_fragen(t("Repeat PIN", "PIN wiederholen"), None)? == p {
            return Some(p);
        } else {
            t("They differ. Once more", "Verschieden. Nochmals")
        });
    }
}

/// Nach zu vielen Fehlversuchen: Wartezeit läuft noch.
pub(crate) fn wartet(z: &Zustand) -> bool {
    z.warten_bis.is_some_and(|b| sys::zeitzaehler().wrapping_sub(b) > u32::MAX / 2)
}

/// Antippen „Entsperren“ oder ein Wisch: ohne PIN frei, sonst Ziffernfeld.
fn weiter(z: &mut Zustand) -> bool {
    if PIN.load(Relaxed) == 0 {
        return true;
    }
    if z.pin.is_none() {
        z.pin = Some(String::new());
        z.meldung = None;
    }
    false
}

/// Programm `@sperre`: liegt über allem, bis entsperrt ist.
pub fn programm() {
    GESPERRT.store(true, Relaxed);
    sys::maske(0xC000_0027);
    let mut z = Zustand::default();
    let mut erst = true;
    let foto = || crate::fotorahmen::NUMMER.load(Relaxed);
    crate::fotorahmen::gleich_weiter();
    // Musik und Radio nur auf dem wachen Schirm und in den neuen Stilen
    let medien = || if SCHONER.load(Relaxed) || kern::thema::oldschool() { None } else { crate::insel::medien() };
    let ungelesen = || crate::notify::UNGESEHEN.load(Relaxed);
    let mut zuletzt = (crate::widgets::stand(), SCHONER.load(Relaxed), (klingelt(), wecker_klingelt()), (0, ungelesen()), foto(), medien());
    sys::debug_text("Sperre: gesperrt");
    loop {
        let ereignis = sys::warte_ereignis_max(if zuletzt.5.is_some() { 25 } else { 100 });
        let frei = match ereignis {
            0 => {
                crate::fotorahmen::takt();
                // Ende der Wartezeit: Ziffernfeld wieder normal zeichnen
                if z.warten_bis.is_some() && !wartet(&z) {
                    z.warten_bis = None;
                    z.meldung = None;
                }
                let jetzt = (crate::widgets::stand(), SCHONER.load(Relaxed), (klingelt(), wecker_klingelt()), (rest(&z), ungelesen()), foto(), medien());
                if jetzt != zuletzt {
                    // aufgeweckt: Ziffernfeld neu, alte Eingabe weg
                    if zuletzt.1 && !jetzt.1 {
                        z.pin = None;
                    }
                    zuletzt = jetzt;
                    zeichnen(&mut z);
                }
                false
            }
            1 => {
                if core::mem::take(&mut erst) {
                    // Ebene 2: über Taskleiste, Tastatur und Meldungen, und
                    // immer aktiv (Wischen erreicht nicht die App darunter)
                    sys::fensterebene(2, u32::MAX, 2);
                }
                ganz_neu(&mut z);
                false
            }
            ereignis @ (2 | 3) => {
                // Ziffern auch von einer Tastatur; jede andere Taste öffnet
                // das Ziffernfeld
                let id = match (ereignis, z.pin.is_some()) {
                    (3, _) => sys::knopf_id() >> 8,
                    (_, offen) => match taste_knopf(sys::taste()) {
                        Some(id) if offen => id,
                        _ if !offen => K_ENTSPERREN,
                        _ => continue,
                    },
                };
                let wartet = wartet(&z);
                let frei = match id {
                    K_ENTSPERREN => weiter(&mut z),
                    id if wecker_knopf(id) => false,
                    // Wirkung kommt gleich darauf (Ereignis 0)
                    id if (K_MEDIEN..K_MEDIEN + 3).contains(&id) => {
                        if let Some(m) = crate::insel::medien()
                            && let Some((_, knopf)) = crate::insel::tasten(&m).get((id - K_MEDIEN) as usize)
                        {
                            kern::fenster::knopf_druecken(m.art.programm(), *knopf);
                        }
                        continue;
                    }
                    K_ABBRUCH => {
                        z.pin = None;
                        false
                    }
                    id if !wartet && ziffernfeld(&mut z, id) => false,
                    // (leer ist kein Versuch: nochmals auf „OK“ getippt)
                    K_OK if !wartet && z.pin.as_ref().is_some_and(|p| !p.is_empty()) => {
                        let p = z.pin.take().unwrap_or_default();
                        if pin_pruefsumme(&p) == PIN.load(Relaxed) {
                            true
                        } else {
                            z.fehler += 1;
                            sys::debug_text(&format!("Sperre: falsche PIN ({}. Versuch)", z.fehler));
                            z.pin = Some(String::new());
                            if z.fehler >= MAX_FEHLER {
                                z.fehler = 0;
                                z.warten_bis = Some(sys::zeitzaehler().wrapping_add(3000));
                                z.gesperrt_mal += 1;
                            } else {
                                z.meldung = Some(t("Wrong PIN", "Falsche PIN"));
                            }
                            false
                        }
                    }
                    _ => false,
                };
                if !frei {
                    zeichnen(&mut z);
                }
                frei
            }
            6 => {
                let m = sys::maus(7);
                if m != 0 && z.pin.is_none() && !SCHONER.load(Relaxed) {
                    let f = weiter(&mut z);
                    if !f {
                        zeichnen(&mut z);
                    }
                    f
                } else {
                    false
                }
            }
            _ => false,
        };
        if frei {
            // Erst gehen, wenn die Wischbewegung zu Ende ist (0,3 s ohne
            // Scrollen, Finger los; höchstens 3 s): sonst bekäme die App
            // darunter den Rest des Wischs (Review Z51). Nach dem Knopf oder
            // der PIN gibt es keinen Rest: gleich gehen
            let t0 = sys::zeitzaehler();
            let mut ruhig_seit = t0;
            while ereignis == 6 && sys::zeitzaehler().wrapping_sub(t0) < 300 {
                if sys::warte_ereignis_max(5) == 6 {
                    let _ = sys::maus(7);
                    ruhig_seit = sys::zeitzaehler();
                }
                if sys::maus(2) & 1 != 0 {
                    ruhig_seit = sys::zeitzaehler();
                }
                if sys::zeitzaehler().wrapping_sub(ruhig_seit) >= 30 {
                    break;
                }
            }
            sys::debug_text("Sperre: entsperrt");
            GESPERRT.store(false, Relaxed);
            crate::notify::UNGESEHEN.store(0, Relaxed);
            crate::fotorahmen::freigeben();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_regeln() {
        assert!(pin_gueltig("1234") && pin_gueltig("12345678"));
        assert!(!pin_gueltig("123") && !pin_gueltig("123456789") && !pin_gueltig("12a4"));
        assert_ne!(pin_pruefsumme("1234"), pin_pruefsumme("1235"));
        assert_ne!(pin_pruefsumme(""), 0);
    }

    #[test]
    fn kopfzeile_sagt_was_klingelt() {
        assert_eq!(kopfzeile(0, "Dienstag, 22.12."), "Dienstag, 22.12.");
        assert_ne!(kopfzeile(1, ""), kopfzeile(2, ""));
        assert!(!kopfzeile(1, "").is_empty() && !kopfzeile(2, "").is_empty());
    }

    #[test]
    fn versatz_bleibt_im_rahmen() {
        for m in 0..120 {
            let (dx, dy) = versatz(m, 200, 100);
            assert!((-100..=100).contains(&dx) && (-50..=50).contains(&dy), "{m}: {dx} {dy}");
        }
        assert_ne!(versatz(0, 200, 100), versatz(1, 200, 100));
    }
}
