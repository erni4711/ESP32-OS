//! Fenstersystem, Ereignisse und Eingabe nach KolibriOS-Vorbild.
//!
//! Jeder Faden (Slot) hat höchstens ein Fenster. Im gepufferten Modus setzt
//! der Compositor dessen RGB565-Puffer zusammen. Im Direktmodus zeichnen
//! Programme in eine ausgeliehene Panelfläche und müssen bei Aufdeckung
//! ihren Inhalt neu zeichnen. Rahmen und Kopf zeichnet der Kern.
//!
//! Alles liegt in einer `Welt` unter einer Sperre; wartende Fäden schlafen an
//! einer gemeinsamen Bedingungsvariable.

use crate::blaettern::Steht;
use crate::abgang::Deckel;
use crate::blende::{Deckung, Richtung, Uhr};
use crate::gepackt::Gepackt;
use crate::grafik::{Clip, Ecken, Farbwelt, Puffer, Zeichner, zu565};
use crate::kacheln::{Anteil, gemessen};
use crate::rollflaeche::{Geholt, Unten};
use crate::schrift::{self, Kodierung};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};

/// Kopf-Bitmaps eines geladenen Skins ([links, oper, basis]), gezeichnet
/// [`Skin::skala`]-fach.
#[derive(Clone, Debug)]
pub struct KopfBilder {
    pub aktiv: [crate::skin::Bild; 3],
    pub inaktiv: [crate::skin::Bild; 3],
}

/// Skin-Werte des Fensterrahmens (KolibriOS: Funktion 48.4/48.7,
/// `skincode.inc`). Ohne geladenen Skin: einfache Farbfläche.
#[derive(Clone, Debug)]
pub struct Skin {
    pub hoehe: i32,
    /// (innen, aussen, rahmen) für aktive / inaktive Fenster.
    pub rahmen_aktiv: (u32, u32, u32),
    pub rahmen_inaktiv: (u32, u32, u32),
    /// Kopffarben ohne Bitmaps.
    pub kopf_aktiv: u32,
    pub kopf_inaktiv: u32,
    /// Schliessen-/Minimieren-Knopf: (x, y, w, h), x < 0 = vom rechten Rand.
    pub knopf_zu: (i32, i32, i32, i32),
    pub knopf_min: (i32, i32, i32, i32),
    /// Titelbereich: links, oben, rechts, unten (48.7).
    pub raender: (i32, i32, i32, i32),
    pub bilder: Option<std::sync::Arc<KopfBilder>>,
    /// Touch-Vergrösserung des Skins.
    pub skala: i32,
    /// Z81: eigene Titelleiste „Federform“ statt der KolibriOS-Bilder.
    pub modern: bool,
}

impl Default for Skin {
    fn default() -> Skin {
        Skin {
            hoehe: 22,
            rahmen_aktiv: (0x1A2C44, 0x1A2C44, 0x2E5A8A),
            rahmen_inaktiv: (0x4A5A6E, 0x4A5A6E, 0x6B7F96),
            kopf_aktiv: 0x2E5A8A,
            kopf_inaktiv: 0x6B7F96,
            knopf_zu: (-20, 3, 16, 16),
            knopf_min: (-38, 3, 16, 16),
            raender: (8, 4, 44, 2),
            bilder: None,
            modern: false,
            skala: 1,
        }
    }
}

/// Fester Fensterrahmen der Skin-Fenster: 1 + 3 + 1 Pixel (KolibriOS).
pub const RAHMEN: i32 = 5;

/// Standardfarben (Funktion 48.3, 10 Einträge).
pub const STANDARDFARBEN: [u32; 10] = [
    0x2E5A8A, // frame
    0x2E5A8A, // grab
    0x8A8A8A, // work_dark
    0xFFFFFF, // work_light
    0xFFFFFF, // grab_text
    0xE6E6E6, // work
    0x3A7AC0, // work_button
    0xFFFFFF, // work_button_text
    0x000000, // work_text
    0x404040, // graph
];

#[derive(Clone, Debug)]
pub struct Knopf {
    pub id: u32,
    /// In Fensterkoordinaten.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub kein_rahmen: bool,
    pub system: bool,
}

/// [`Welt::tippziel`]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tippziel {
    faden: u32,
    slot: Option<usize>,
    knopf: u32,
    aktiv: Option<usize>,
}

impl Tippziel {
    /// Hat sich dort seit dem Tipp auf `davor` etwas geändert? Dass dieser
    /// sein eigenes Fenster nach vorn holte, zählt nicht.
    pub fn anders_als(&self, davor: &Tippziel) -> bool {
        self.knopf != davor.knopf || self.anderes_fenster(davor)
    }

    /// Liegt dort jetzt ein anderes Fenster, oder kam eines davor?
    pub fn anderes_fenster(&self, davor: &Tippziel) -> bool {
        self.faden != davor.faden || self.aktiv != davor.aktiv && self.aktiv != davor.slot
    }
}

/// Gleich grosse Flächen in Reihen und Spalten, die antippbar sind, ohne
/// Knöpfe zu sein (Spielfelder, Karten): Die unter dem Finger leuchtet sofort,
/// auch wenn das Programm erst auf das Loslassen antwortet.
/// `sys::tippfelder`.
#[derive(Clone, Copy, Debug)]
pub struct Tippfeld {
    /// Das erste (x, y, w, h).
    pub lage: (i32, i32, i32, i32),
    /// Von einem zum nächsten nach rechts und nach unten.
    pub schritt: (i32, i32),
    /// Spalten, Zeilen.
    pub anzahl: (i32, i32),
    /// Radius der Ecken.
    pub rund: i32,
}

impl Tippfeld {
    /// Ein einzelnes.
    pub fn eins(lage: (i32, i32, i32, i32), rund: i32) -> Tippfeld {
        Tippfeld { lage, schritt: (lage.2.max(1), lage.3.max(1)), anzahl: (1, 1), rund }
    }

    /// Das Feld bei (px, py).
    fn bei(&self, px: i32, py: i32) -> Option<(i32, i32, i32, i32)> {
        let (x, y, w, h) = self.lage;
        let (s, z) = ((px - x).div_euclid(self.schritt.0), (py - y).div_euclid(self.schritt.1));
        let (fx, fy) = (x + s * self.schritt.0, y + z * self.schritt.1);
        ((0..self.anzahl.0).contains(&s) && (0..self.anzahl.1).contains(&z) && px < fx + w && py < fy + h).then_some((fx, fy, w, h))
    }
}

/// Bild eines Fensters.
pub type Bild = std::sync::Arc<Mutex<Puffer>>;

pub struct Fenster {
    pub x: i32,
    pub y: i32,
    /// Echte Grösse (KolibriOS-Grösse + 1).
    pub w: i32,
    pub h: i32,
    /// Y: 0..4 (Funktion 0).
    pub stil: u32,
    /// X-Bits: 1 Titel, 2 relativ zum Arbeitsbereich, 4 nicht füllen, 8 Verlauf.
    pub flags: u32,
    pub arbeit: u32,
    pub kopf: u32,
    pub titel: String,
    /// Z159: Titel, mit dem das Programm das Fenster zuletzt definiert hat
    pub titel_zuletzt: String,
    /// Bild des Fensters, mit eigener Sperre (Z95): Sein Programm zeichnet
    /// hinein, ohne die Fensterwelt zu sperren – Anzeige und Finger laufen
    /// weiter. Reihenfolge: erst die Welt, dann das Bild, nie umgekehrt.
    pub buf: Bild,
    /// Bei knappem Speicher steht das Bild gepackt hier und `buf` ist leer
    /// ([`crate::ablegen`]); dazu, wie das System dabei aussah.
    pub(crate) gepackt: Option<std::sync::Arc<Gepackt>>,
    pub(crate) gepackt_bei: (u32, u8, bool),
    /// Es wurde dabei kaum kleiner: nicht noch einmal versuchen.
    pub(crate) packt_schlecht: bool,
    /// Das abgelegte Bild ist nicht genau das, was zu sehen sein soll: Das
    /// Programm malt es ab dann (1/100 s) neu, sobald es jemand sieht.
    pub(crate) nachmalen: Option<u32>,
    /// Es stimmt bis auf feine Unterschiede: Dafür muss kein anderes weichen.
    pub(crate) ungefaehr: bool,
    /// Rahmen und Titel sollten neu, während das Programm zeichnete: es holt
    /// das nach (`rahmen_neu`).
    pub rahmen_offen: bool,
    pub knoepfe: Vec<Knopf>,
    /// Q2.3: Knöpfe vor dem laufenden Neuzeichnen (12.1 bis 12.2) – ein
    /// Druck in dieser Zeit findet seinen Knopf hier (vorher ging er
    /// verloren: Taskleiste beim schnellen Auf und Zu des Startmenüs).
    pub knoepfe_vorher: Vec<Knopf>,
    pub minimiert: bool,
    /// Gespeicherte Lage vor dem Maximieren.
    pub vor_max: Option<(i32, i32, i32, i32)>,
    /// ESP32-OS (Z102): Innenrand (links, oben, rechts, unten) zwischen Rahmen
    /// und Arbeitsbereich, siehe [`crate::sys::fenster_fuellend`].
    pub innenrand: (i32, i32, i32, i32),
    pub immer_oben: bool,
    pub unbeweglich: bool,
    /// ESP32-OS (Z116): Fenster zu einem anderen desselben Programms
    /// (Rückfrage, Dialog). Es minimiert nur mit ihm zusammen und hat im
    /// neuen Aussehen dafür keinen eigenen Knopf.
    pub zugehoerig: bool,
    /// Ebene (Funktion 18.25): -2 Hintergrund, -1 immer hinten, 0 normal,
    /// 1 immer oben. Fenster ≠ 0 werden nie „aktiv“ (kein Tastaturfokus).
    pub ebene: i32,
    /// Zeiger des Fensters (37.5); 0 = Standardpfeil.
    pub zeiger: u32,
    /// Zeichenfläche (Fensterkoordinaten x, y, w, h): Ein Finger, der hier
    /// aufsetzt, drückt sofort die linke Taste und zieht (kein Wischen/
    /// Scrollen) – für Malprogramme (`sys::zeichenflaeche_setzen`).
    pub zeichenflaeche: Option<(i32, i32, i32, i32)>,
    /// Z138: eine zweite (`sys::zeichenflaeche_zweite`)
    pub zeichenflaeche2: Option<(i32, i32, i32, i32)>,
    /// Antippbare Flächen ohne Knopf, das letzte liegt oben.
    pub tippfelder: Vec<Tippfeld>,
    /// S5: Fenster mit Skin ohne Flag „relativ“ (KolibriOS-Programme, die in
    /// Fensterkoordinaten zeichnen und die Höhe der KolibriOS-Titelleiste
    /// annehmen): Inhalt um so viel nach unten, wie die Touch-Titelleiste
    /// höher ist; das Fenster ist um so viel höher. 0 sonst.
    pub versatz: i32,
    /// Z81: Umriss, mit dem der Rahmen zuletzt gezeichnet wurde, und was der
    /// Grund des Arbeitsbereichs ist (Glas oder eine Farbe).
    pub umriss_rahmen: Umriss,
    pub grund: crate::thema::Grundart,
    /// Z81: nur hier zeichnen (x, y, w, h im Arbeitsbereich), siehe
    /// `sys::malbereich`.
    pub malbereich: Option<(i32, i32, i32, i32)>,
    /// Z81: Der Arbeitsbereich ist eben mit dem Grund gefüllt worden, seither
    /// hat niemand darin gezeichnet (`sys::grund_frisch`).
    pub grund_frisch: bool,
}

/// Z81: hervorgehobener Knopf: Slot, Rechteck im Fenster, ob er auf hellem
/// Grund liegt, wann der Finger losliess (ns; None = er liegt noch) und wie
/// stark es deckt (von 32).
#[derive(Clone, Copy, Debug)]
struct Leuchten {
    slot: usize,
    lage: (i32, i32, i32, i32),
    hell: bool,
    los: Option<u64>,
    deckung: i32,
    /// Ein Tippfeld mit diesem Eckenradius, kein Knopf.
    feld: Option<i32>,
    /// Dort ist eine Kapsel gezeichnet ([`kapsel`]).
    kapsel: bool,
}

/// So lange klingt ein Knopf nach dem Loslassen aus. Das ist die Antwort auf
/// das Loslassen, die nicht vom Programm abhängt: Seine neue Seite braucht am
/// Gerät bis 150 ms.
const NACHLEUCHTEN_NS: u64 = 180_000_000;
/// Hat sich etwas geändert, das die Antwort auf die letzte Berührung sein
/// kann? Nicht das weitere Ausklingen eines Knopfs und nichts neben dem
/// berührten Fenster, etwa die Uhr. (Für die Messung, nach wie vielen Bildern
/// eine Berührung zu sehen ist.)
pub static ANDERES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Weckt die Bildausgabe, sobald [`ANDERES`] gilt. Ohne das sah sie nur alle
/// ein bis zwei Millisekunden nach, und dem ersten Bild eines Wischs fehlte
/// am Ende eine halbe (Waveshare, Kalender, K363).
pub static WECKEN: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
/// Grössere Knöpfe (ganze Flächen) leuchten nicht.
const LEUCHTEN_MAX: i32 = 60_000;

/// So stark deckt der Knopf unter dem Finger (von 32).
fn leuchten_voll(hell: bool) -> i32 {
    if hell { 5 } else { 7 }
}

/// … und `t` ns nach dem Loslassen: gleich eine Stufe weniger, dann
/// gleichmässig bis nichts mehr da ist.
fn leuchten_rest(hell: bool, t: u64) -> i32 {
    let (n, t) = (leuchten_voll(hell) as u64 - 1, t.min(NACHLEUCHTEN_NS));
    (n * (NACHLEUCHTEN_NS - t)).div_ceil(NACHLEUCHTEN_NS) as i32
}

/// Z81: Neue Fenster blenden ein (Einstellungen → Personalisieren →
/// Animationen; nicht im Stil „KolibriOS“). Am PC aus: die Tests vergleichen
/// Bilder gleich nach dem Öffnen.
pub static BEWEGUNG: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(cfg!(target_os = "espidf"));

/// Z81: Fenster, das gerade erscheint. Bis sein Programm es fertig
/// gezeichnet hat, ist es noch nicht zu sehen (kein halbes Fenster).
#[derive(Clone, Copy, Debug)]
struct Einblenden {
    slot: usize,
    angelegt: u64,
    seit: Option<Uhr>,
    deckung: Deckung,
    /// Stufen bisher (Messwert)
    stufen: u32,
    /// So lange dauert es auf einer kleinen Fläche (ns).
    dauer: u64,
}

/// Ein Bild als Grund eines Rechtecks ([`Welt::grund`]), in Gerätepunkten:
/// `b` × `h` Punkte ab `px`. Gebraucht werden daraus `masse` Punkte ab
/// (`x`, `y`); im Rechteck stehen sie bei `nach`.
#[derive(Clone, Copy, Debug)]
pub struct Grund {
    pub px: *const u16,
    pub b: usize,
    pub h: usize,
    pub x: usize,
    pub y: usize,
    pub nach: (usize, usize),
    pub masse: (usize, usize),
    /// Nicht Zeile für Zeile, sondern nur die gebrauchten: `erste` und
    /// Schrittweite (16.16) ab `y` ([`Grund::reihe`])
    pub mager: Option<(i32, i32)>,
}

impl Grund {
    /// Die `i`-te Zeile, die gebraucht wird, steht im Bild auf dieser Höhe.
    pub fn reihe(&self, i: usize) -> usize {
        self.y + self.mager.map_or(i, |(erste, s)| crate::vorschau::stelle(erste + i as i32, s))
    }

    /// `r` (auf 4 Punkte ausgerichtet) im Bild `q`, das bei (`x`, `y`) steht;
    /// None, wenn es nicht ganz darin liegt.
    pub(crate) fn von(q: &Puffer, x: i32, y: i32, r: Clip) -> Option<Grund> {
        let m = q.mass;
        let g = m.clip(r);
        let (x, y) = (g.x0 - m.kante(x), g.y0 - m.kante(y));
        let (b, h) = (q.gw(), q.gh());
        let passt = x >= 0 && y >= 0 && x + g.x1 - g.x0 <= b as i32 && y + g.y1 - g.y0 <= h as i32;
        passt.then_some(Grund { px: q.px.as_ptr(), b, h, x: x as usize, y: y as usize, nach: (0, 0), masse: ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize), mager: None })
    }

    /// Wie [`Grund::von`] für ein abgelegtes Bild: das Hintergrundbild, auf
    /// dem es liegt; was darauf ist, kommt darüber.
    fn aus_gepacktem(q: &Gepackt, x: i32, y: i32, r: Clip) -> Option<Grund> {
        let g = q.mass.clip(r).verschoben(-q.mass.kante(x), -q.mass.kante(y));
        let masse = ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize);
        let (x, y) = (usize::try_from(g.x0).ok()?, usize::try_from(g.y0).ok()?);
        let px = q.grund((x, y, masse.0, masse.1))?;
        let (b, h) = q.geraet();
        Some(Grund { px: px.as_ptr(), b, h, x, y, nach: (0, 0), masse, mager: None })
    }

    /// Nur, was von `r` im Bild `q` bei (`x`, `y`) liegt, und davon nur der
    /// Teil `nur` des Bilds.
    pub(crate) fn teil(q: &Puffer, x: i32, y: i32, r: Clip, nur: Option<Clip>) -> Option<Grund> {
        let m = q.mass;
        let g = m.clip(r);
        let (qx, qy) = (m.kante(x), m.kante(y));
        let alles = Clip { x0: 0, y0: 0, x1: q.gw() as i32, y1: q.gh() as i32 };
        let t = nur.map_or(alles, |n| m.clip(n).schnitt(alles)).verschoben(qx, qy).schnitt(g);
        (!t.leer()).then(|| Grund {
            px: q.px.as_ptr(),
            b: q.gw(),
            h: q.gh(),
            x: (t.x0 - qx) as usize,
            y: (t.y0 - qy) as usize,
            nach: ((t.x0 - g.x0) as usize, (t.y0 - g.y0) as usize),
            masse: ((t.x1 - t.x0) as usize, (t.y1 - t.y0) as usize),
            mager: None,
        })
    }

    /// Füllt es das ganze Rechteck `g` (Gerätepunkte)?
    pub(crate) fn ganz(&self, g: Clip) -> bool {
        self.nach == (0, 0) && self.masse == ((g.x1 - g.x0) as usize, (g.y1 - g.y0) as usize)
    }

    /// Lässt am Rand weg, was der Kasten `k` (Gerätepunkte im Rechteck) ganz
    /// verdeckt; bleibt mehr als ein Streifen übrig, bleibt alles.
    fn ohne(mut self, k: Clip) -> Grund {
        let r = Clip { x0: self.nach.0 as i32, y0: self.nach.1 as i32, x1: (self.nach.0 + self.masse.0) as i32, y1: (self.nach.1 + self.masse.1) as i32 };
        let mut n = r;
        if k.y0 <= r.y0 && k.y1 >= r.y1 {
            if k.x0 <= r.x0 {
                n.x0 = k.x1.clamp(r.x0, r.x1);
            } else if k.x1 >= r.x1 {
                n.x1 = k.x0.clamp(r.x0, r.x1);
            }
        } else if k.x0 <= r.x0 && k.x1 >= r.x1 {
            if k.y0 <= r.y0 {
                n.y0 = k.y1.clamp(r.y0, r.y1);
            } else if k.y1 >= r.y1 {
                n.y1 = k.y0.clamp(r.y0, r.y1);
            }
        }
        if !n.leer() {
            (self.x, self.y) = (self.x + (n.x0 - r.x0) as usize, self.y + (n.y0 - r.y0) as usize);
            self.nach = (n.x0 as usize, n.y0 as usize);
            self.masse = ((n.x1 - n.x0) as usize, (n.y1 - n.y0) as usize);
        }
        self
    }
}

/// Was halb durchsichtig über einem Rechteck liegt ([`Welt::schleier`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schleier {
    /// Fenster in diesem Slot, das erscheint
    Fenster(usize),
    /// Altes Bild, das verschwindet ([`Welt::abgaenge`])
    Abgang(usize),
    /// Kein Schleier: Das Fenster in diesem Slot deckt nur einen Teil des
    /// Rechtecks, seine Kante läuft hindurch ([`Welt::kante`]).
    Kante(usize),
    /// Dasselbe, aber gerade abgeschnitten, und darunter fehlt es im Grund:
    /// Das Bild gehört gleich ins Ziel ([`Welt::direkt`]).
    Direkt(usize),
    /// Auch keiner: Inhalt, der über seinen Grund rollt; was frei ist, trägt
    /// eine eigene Farbe ([`crate::rollflaeche`]).
    Rolle,
    /// Ein Teil einer Karte der App-Übersicht, noch in seiner Grösse
    /// ([`crate::vorschau`]).
    Karte(crate::vorschau::Kartenteil),
    /// Ein Teil einer Seite, die am Finger wandert (0 = die linke)
    /// ([`crate::blaettern`]).
    Seite(usize),
}

impl Schleier {
    /// So lang sind die Zeilen, in denen sein Bild `q` neben dem Ziel liegt,
    /// dessen Zeilen `ziel` Punkte haben.
    pub fn zeile(self, q: &Grund, ziel: usize) -> usize {
        if let Schleier::Karte(_) = self { crate::vorschau::zeilenbreite(q.masse.0, q.mager.is_some()) } else { ziel }
    }

    /// So viel Platz braucht es dort höchstens.
    pub fn punkte(self, q: &Grund, ziel: usize) -> usize {
        self.zeile(q, ziel) * (q.nach.1 + q.masse.1)
    }
}

/// Fenster bei (`x`, `y`) in `z` setzen, aber nichts von dem, was in `sicht`
/// liegt: Bildschirm, in Gerätepunkten. (Im krummen Massstab liegt ihr Rand
/// logisch gerechnet bis zu einen Punkt daneben: Der bliebe leer.)
fn ausserhalb(z: &mut Zeichner<'_>, bild: &Puffer, (x, y): (i32, i32), sicht: Clip) {
    z.geraet(|g, l| {
        let kasten = l.kasten(x, y, bild.w as i32, bild.h as i32);
        let alt = g.clip;
        let v = sicht.verschoben(g.ox, g.oy).schnitt(alt);
        if v.leer() {
            return g.puffer_geraet(bild, kasten);
        }
        for c in [Clip { y1: v.y0, ..alt }, Clip { y0: v.y1, ..alt }, Clip { x1: v.x0, y0: v.y0, y1: v.y1, ..alt }, Clip { x0: v.x1, y0: v.y0, y1: v.y1, ..alt }] {
            if !c.leer() {
                g.clip = c;
                g.puffer_geraet(bild, kasten);
            }
        }
        g.clip = alt;
    });
}

/// Krummer Massstab: Ein eckiges Fenster kann auf dem Schirm einen Punkt
/// grösser sein als sein Bild, den ergänzt nur `Zeichner::puffer`. Liegt er
/// im Rechteck `r`? Dann darf das Bild nicht vorgeholt werden: An der Stelle
/// stünde noch, was vorher dort lag (Menü mit falscher Spalte am Rand,
/// solange es erscheint).
fn rand_ergaenzt(bild: &Puffer, (x, y): (i32, i32), r: Clip) -> bool {
    let m = bild.mass;
    let g = m.clip(r);
    let fehlt = |ab: i32, n: usize, punkte: usize, von: i32, bis: i32| (m.kante(ab) + punkte as i32).max(von) < m.kante(ab + n as i32).min(bis);
    fehlt(x, bild.w, bild.gw(), g.x0, g.x1) || fehlt(y, bild.h, bild.gh(), g.y0, g.y1)
}

/// Fertige Bilder für ein Rechteck ([`Welt::bilder`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bilder {
    /// Es bildet ganz allein den Grund.
    pub grund: Option<Grund>,
    pub schleier: Option<(Schleier, Grund)>,
    /// H6: Hier rollt ein Inhalt. Welches seiner Bilder `grund` ist, und ob
    /// gar keiner darüber liegt.
    pub rolle: Option<(Unten, bool)>,
    /// … und sonst gibt es hier nichts zu zeichnen ([`Welt::rollt_allein`]).
    pub allein: bool,
    /// `grund` ist diese Karte der App-Übersicht.
    pub karte: Option<usize>,
    /// `grund` ist dieses alte Bild.
    pub deckel: Option<Deckel>,
}

/// Was beim Zusammensetzen eines Rechtecks schon im schnellen Speicher liegt.
#[derive(Clone, Copy, Default)]
pub(crate) struct Vorgeholt<'a> {
    /// Der Grund ([`Welt::grund`]) steht schon im Ziel.
    pub grund: bool,
    /// Das Bild des Schleiers, Zeilen so lang wie die des Ziels.
    pub schleier: Option<(Schleier, &'a [u16])>,
    /// Wie in [`Bilder`].
    pub rolle: Option<(Unten, bool)>,
    pub karte: Option<usize>,
    pub deckel: Option<Deckel>,
    /// Auch zeichnen, was ein altes Bild verdeckt (zum Vergleich, Tests)
    pub alles: bool,
}

impl Vorgeholt<'_> {
    pub(crate) fn ist(&self, s: Schleier) -> bool {
        self.schleier.is_some_and(|v| v.0 == s)
    }

    /// Das Bild von `s`, wenn es schon da ist.
    pub(crate) fn bild(&self, s: Schleier) -> Option<&[u16]> {
        self.schleier.filter(|v| v.0 == s).map(|v| v.1)
    }

    /// Den Schleier so stark über das Ziel legen, wie er deckt.
    pub(crate) fn mischen(&self, z: &mut Zeichner<'_>, deckung: Deckung) {
        let Some((_, px)) = self.schleier else { return };
        let m = z.p.mass;
        let c = m.clip(z.clip);
        let gw = z.p.gw();
        let (ox, oy, x0) = (m.kante(z.ox), m.kante(z.oy), c.x0.max(0));
        let y0 = c.y0.max(0);
        let ab = y0 as usize * gw + x0 as usize;
        gemessen(Anteil::Mischen, || {
            deckung.felder(Clip { x0: x0 - ox, y0: y0 - oy, x1: c.x1 - ox, y1: c.y1 - oy }, |x, (y, schritt, n), a| {
                let ab = ab + y * gw + x.start;
                crate::grafik::mischen_feld(&mut z.p.px[ab..], &px[ab..], schritt * gw, x.len(), n, a);
            });
        });
        z.beruehrt = z.beruehrt.vereinigung(z.clip);
    }
}

/// So weit unter seinem Platz steht ein Fenster, das erst zum Teil deckt.
/// Menüs enthalten ringsum ein Stück Hintergrund: die bleiben stehen.
fn einblenden_weg(f: &Fenster, deckung: Deckung) -> i32 {
    if matches!(f.stil, 3 | 4) { (32 - deckung.gleich()) * EINBLENDEN_WEG / 24 } else { 0 }
}

/// Messwert fürs Board: Stufen << 16 | Dauer (ms) des letzten Einblendens;
/// der Desktop holt ihn ab und schreibt ihn ins Log.
pub static EINBLENDEN_MESSUNG: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Dauer des Einblendens, und wie lange höchstens auf das Programm gewartet
/// wird.
const EINBLENDEN_NS: u64 = 110_000_000;
const EINBLENDEN_WARTEN_NS: u64 = 600_000_000;
/// Ein leeres Fenster ([`crate::startbild`]) beeilt sich: Danach kommt noch
/// sein Inhalt.
const EINBLENDEN_LEER_NS: u64 = 80_000_000;
/// So viele Punkte steigt ein Programmfenster dabei auf.
pub(crate) const EINBLENDEN_WEG: i32 = 8;

/// Z81: Radius der Fensterecken: schwebende Fenster, und solche über die
/// ganze Breite (die lassen ringsum etwas Hintergrund frei).
const ECKE_FREI: i32 = 22;
const ECKE_BREIT: i32 = 20;
const LUFT: i32 = 3;
/// Breite des Schattens und wie weit er nach unten rückt.
const SCHATTEN: i32 = 18;
const SCHATTEN_VERSATZ: i32 = 6;

/// Stelle eines Fensters, das gleich geht ([`Welt::spur`]).
pub(crate) struct Spur {
    huelle: Clip,
    kasten: Clip,
    umriss: Umriss,
}

/// Umriss eines Fensters: so viel fehlt ringsum, und die Ecken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Umriss {
    pub luft: i32,
    pub ecken: Ecken,
}

/// Fallen die Kanten eines Fensters nicht immer auf ganze Gerätepunkte?
fn krumm(mass: crate::mass::Mass) -> bool {
    !mass.eins() && mass != crate::mass::Mass::ZWEI
}

impl Umriss {
    /// So weit vom Rand des Kastens an deckt das Fenster überall. (Bei
    /// krummem Massstab endet sein Bild bis zu einen Gerätepunkt früher.)
    fn innen(self, mass: crate::mass::Mass) -> i32 {
        self.luft + i32::from(self != Umriss::default() && krumm(mass))
    }

    /// Deckt ein Fenster mit diesem Umriss und Kasten `k` (x, y, Breite,
    /// Höhe) das Rechteck `r` ganz, ohne Ecke und Schatten darin?
    pub(crate) fn bedeckt(self, (fx, fy, b, h): (i32, i32, i32, i32), r: Clip, mass: crate::mass::Mass) -> bool {
        let luft = self.innen(mass);
        // (krummer Massstab: auch die Ecke beginnt bis zu einen Punkt früher)
        let rund = luft + self.ecken.max();
        let in_x = |n: i32| fx + n <= r.x0 && fx + b - n >= r.x1;
        let in_y = |n: i32| fy + n <= r.y0 && fy + h - n >= r.y1;
        in_x(luft) && in_y(luft) && (in_x(rund) || in_y(rund))
    }

    /// Der grösste Teil des Rechtecks `r`, den ein solches Fenster bis an
    /// zwei gegenüberliegende Seiten ganz deckt (Gerätepunkte im Rechteck);
    /// leer, wenn eine Ecke darin liegt.
    fn deckt(self, (fx, fy, b, h): (i32, i32, i32, i32), r: Clip, mass: crate::mass::Mass) -> Clip {
        let luft = self.innen(mass);
        let k = Clip { x0: fx + luft, y0: fy + luft, x1: fx + b - luft, y1: fy + h - luft }.schnitt(r);
        if k.leer() || !self.bedeckt((fx, fy, b, h), k, mass) {
            return Clip { x0: 0, y0: 0, x1: 0, y1: 0 };
        }
        let (g, k) = (mass.clip(r), mass.clip(k));
        // (krummer Massstab: siehe `innen`)
        let ab = i32::from(krumm(mass));
        let innen = |a: i32, rand: i32| if a == rand { 0 } else { ab };
        Clip { x0: k.x0 - g.x0 + innen(k.x0, g.x0), y0: k.y0 - g.y0 + innen(k.y0, g.y0), x1: k.x1 - g.x0 - innen(k.x1, g.x1), y1: k.y1 - g.y0 - innen(k.y1, g.y1) }
    }
}

/// Zugriff auf ein Fensterbild ([`Welt::bild_von`]).
pub(crate) enum Gesperrt<'a> {
    Fest(&'a Puffer),
    Jetzt(MutexGuard<'a, Puffer>),
}

impl core::ops::Deref for Gesperrt<'_> {
    type Target = Puffer;
    fn deref(&self) -> &Puffer {
        match self {
            Gesperrt::Fest(p) => p,
            Gesperrt::Jetzt(g) => g,
        }
    }
}

/// Bild mit eigener Sperre aus einem Puffer.
pub fn bild_aus(p: Puffer) -> Bild {
    std::sync::Arc::new(Mutex::new(p))
}

pub(crate) fn speicher_je_pid() -> Vec<(u32, usize)> {
    mit_welt(|world| {
        let mut seen = Vec::new();
        let mut totals: Vec<(u32, usize)> = Vec::new();
        for slot in world.slots.iter().flatten() {
            if let Some(window) = slot.fenster.as_ref() {
                let key = std::sync::Arc::as_ptr(&window.buf);
                if seen.contains(&key) { continue; }
                seen.push(key);
                let bytes = window.bild().px.capacity() * core::mem::size_of::<u16>();
                if let Some(total) = totals.iter_mut().find(|total| total.0 == slot.pid) {
                    total.1 += bytes;
                } else {
                    totals.push((slot.pid, bytes));
                }
            }
        }
        totals
    })
}

impl Fenster {
    /// Create a simple window record with a solid initial image.
    pub fn neu(x: i32, y: i32, w: i32, h: i32, farbe: u32) -> Self {
        Self {
            x,
            y,
            w,
            h,
            stil: 1,
            flags: 0,
            arbeit: 0,
            kopf: 0,
            titel: String::new(),
            titel_zuletzt: String::new(),
            buf: bild_aus(Puffer::neu(w.max(0) as usize, h.max(0) as usize, farbe)),
            gepackt: None,
            gepackt_bei: (0, 0, false),
            packt_schlecht: false,
            nachmalen: None,
            ungefaehr: false,
            rahmen_offen: false,
            knoepfe: Vec::new(),
            knoepfe_vorher: Vec::new(),
            minimiert: false,
            vor_max: None,
            innenrand: (0, 0, 0, 0),
            immer_oben: false,
            unbeweglich: false,
            zugehoerig: false,
            ebene: 0,
            zeiger: 0,
            zeichenflaeche: None,
            zeichenflaeche2: None,
            tippfelder: Vec::new(),
            versatz: 0,
            umriss_rahmen: Umriss::default(),
            grund: crate::thema::Grundart::Farbe,
            malbereich: None,
            grund_frisch: false,
        }
    }

    /// Bild sperren (wartet, solange das Programm gerade hineinzeichnet).
    pub fn bild(&self) -> MutexGuard<'_, Puffer> {
        self.buf.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bild sperren, wenn gerade niemand hineinzeichnet.
    pub(crate) fn bild_frei(&self) -> Option<MutexGuard<'_, Puffer>> {
        wenn_frei(&self.buf)
    }

    /// Knopf (Fensterkoordinaten) dazu. Gleicher Knopf (Kennung und Rechteck)
    /// noch einmal: ersetzen statt doppelt anlegen – so zeichnet ein Programm
    /// einen Knopf neu, ohne ihn vorher zu löschen (sonst träfe ein Klick
    /// dazwischen ins Leere). Gleiche Kennung an anderer Stelle bleibt ein
    /// weiterer Knopf (KolibriOS).
    pub(crate) fn knopf_eintragen(&mut self, neu: Knopf) {
        let voll = self.knoepfe.len() >= crate::sys::KNOEPFE_MAX;
        match self.knoepfe.iter_mut().find(|k| !k.system && k.id == neu.id && (k.x, k.y, k.w, k.h) == (neu.x, neu.y, neu.w, neu.h)) {
            Some(k) => k.kein_rahmen = neu.kein_rahmen,
            None if !voll => self.knoepfe.push(neu),
            None => {}
        }
    }

    /// Abbild zum Zeichnen ohne Sperre der Welt: dasselbe Bild, ohne Knöpfe.
    pub(crate) fn abbild(&self) -> Fenster {
        Fenster { titel: self.titel.clone(), titel_zuletzt: String::new(), buf: self.buf.clone(), gepackt: self.gepackt.clone(), knoepfe: Vec::new(), knoepfe_vorher: Vec::new(), tippfelder: Vec::new(), ..*self }
    }

    /// Z81: Umriss auf dem Bildschirm; Dienste und Fenster ohne Titelleiste
    /// bleiben Rechtecke.
    pub fn umriss(&self, bildschirm_w: i32) -> Umriss {
        if !matches!(self.stil, 3 | 4) || self.ebene != 0 || crate::thema::oldschool() {
            Umriss::default()
        } else if self.w < bildschirm_w {
            Umriss { luft: 0, ecken: Ecken::rund(ECKE_FREI) }
        } else {
            Umriss { luft: LUFT, ecken: Ecken::rund(ECKE_BREIT) }
        }
    }

    /// Alles zwischen Titelleiste und Rahmen (Fenster mit Skin).
    fn inneres(&self, skin: &Skin) -> (i32, i32, i32, i32) {
        (RAHMEN, skin.hoehe, self.w - 2 * RAHMEN, self.h - skin.hoehe - RAHMEN)
    }

    /// Arbeitsbereich (x, y, w, h) relativ zum Fenster.
    pub fn arbeitsbereich(&self, skin: &Skin) -> (i32, i32, i32, i32) {
        match self.stil {
            3 | 4 => {
                let (l, o, r, u) = self.innenrand;
                let (x, y, w, h) = self.inneres(skin);
                (x + l, y + o, w - l - r, h - o - u)
            }
            0 | 2 if self.flags & 1 != 0 => (1, 21, self.w - 2, self.h - 22),
            0 | 2 => (1, 1, self.w - 2, self.h - 2),
            _ => (0, 0, self.w, self.h),
        }
    }

    /// Clientbox wie im KolibriOS-Kern (`window.inc`,
    /// `set_window_clientbox`): mit Flag „relativ“ (0x20 im Stil) der
    /// Arbeitsbereich, sonst das ganze Fenster (0, 0, Breite − 1, Höhe − 1
    /// wie `box`). Gilt für Funktion 9 und 37.1.
    pub fn clientbox(&self, skin: &Skin) -> (i32, i32, i32, i32) {
        if self.flags & 2 != 0 { self.arbeitsbereich(skin) } else { (0, self.versatz, self.w - 1, self.h - 1 - self.versatz) }
    }

    /// Ursprung der Zeichen-, Knopf- und Mauskoordinaten des Programms
    /// (relativ zum Fenster): Arbeitsbereich mit Flag „relativ“, sonst die
    /// Fensterecke (S5: um `versatz` tiefer).
    pub fn ursprung(&self, skin: &Skin) -> (i32, i32) {
        if self.flags & 2 != 0 {
            let (ax, ay, _, _) = self.arbeitsbereich(skin);
            (ax, ay)
        } else {
            (0, self.versatz)
        }
    }

    pub fn enthaelt(&self, x: i32, y: i32) -> bool {
        !self.minimiert && x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Eintrag der Fensterliste (Taskleiste).
#[derive(Clone, Debug)]
pub struct FensterInfo {
    pub slot: usize,
    pub pid: u32,
    pub tid: u32,
    pub titel: String,
    pub aktiv: bool,
    pub minimiert: bool,
    pub ebene: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektZeichenfehler {
    KeinFenster,
    KeinZiel,
    UngueltigeFlaeche,
    UngueltigerZeiger,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektZielFehler {
    NichtAktiv,
    BereitsBelegt,
    UngueltigeFlaeche,
    KeinSpeicher,
}

struct AppZeichenpuffer {
    bild: Puffer,
    besitzer: Option<(usize, usize, bool)>,
}

#[derive(Clone)]
pub struct DirektZeiger {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    flip: bool,
    pixel: [u16; 32 * 32],
}

impl DirektZeiger {
    pub fn wiederherstellen(&self, ziel: &mut [u16]) -> Result<(), DirektZeichenfehler> {
        if self.w.checked_mul(self.h) != Some(ziel.len()) {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        for y in 0..32usize {
            for x in 0..32usize {
                let (px, py) = (self.x + x as i32, self.y + y as i32);
                if px < 0 || py < 0 || px >= self.w as i32 || py >= self.h as i32 { continue; }
                let (px, py) = (px as usize, py as usize);
                let i = if self.flip { px * self.h + self.h - 1 - py } else { (self.w - 1 - px) * self.h + py };
                ziel[i] = self.pixel[y * 32 + x];
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DirektZiel {
    pub(crate) ptr: core::ptr::NonNull<u16>,
    pub(crate) len: usize,
    pub(crate) flip: bool,
}

// The registered target is only dereferenced while holding the world mutex;
// its scoped session or single-framebuffer guard controls its lifetime.
unsafe impl Send for DirektZiel {}

pub(crate) struct Einzelbild {
    pub(crate) ziel: DirektZiel,
    pub(crate) besitzer: Option<u32>,
    pub(crate) geaendert: bool,
}

/// Zustand eines Fadens (KolibriOS-Slot).
pub struct FadenZ {
    pub tid: u32,
    pub pid: u32,
    pub name: String,
    pub maske: u32,
    pub redraw: bool,
    pub tasten: VecDeque<u32>,
    /// So oft kam das Ereignis „Taste“, ohne dass das Programm eine holte
    pub tasten_uebersehen: u8,
    /// Gedrückte Knöpfe (Funktion 17), älteste zuerst. Eine Warteschlange
    /// statt eines Platzes: beim schnellen Tippen auf der Bildschirmtastatur
    /// kommt der nächste Klick, bevor der Dienst den vorigen geholt hat –
    /// mit nur einem Platz überschrieb er ihn (Q2.1).
    pub gedrueckte_knoepfe: VecDeque<u32>,
    /// Q2.2: Das Programm zeichnet gerade neu (Funktion 12.1 bis 12.2), seit
    /// diesem Zeitpunkt (ns). Der Bildschirm übernimmt sein Fenster erst
    /// danach – sonst käme ein halb gezeichnetes Fenster auf den Schirm.
    pub neuzeichnen_seit: Option<u64>,
    pub(crate) direkt_redraw: DirektRedraw,
    /// Z100: Knopf, der eine Ebene zurück führt (0 = keiner), für das
    /// Wischen vom linken Rand; gilt bis zum nächsten ganzen Neuzeichnen.
    pub zurueck: u32,
    /// Innenrand für den nächsten Aufruf von Funktion 0
    pub innenrand: (i32, i32, i32, i32),
    /// ESP32-OS (Z116): Das Fenster dieses Fadens ist eine Rückfrage oder ein
    /// Dialog, auf dessen Antwort das Programm wartet ([`crate::sys::rueckfrage`]).
    pub rueckfrage: bool,
    /// Ebene, in der sein nächstes Fenster entsteht ([`crate::sys::fensterebene`],
    /// gerufen, bevor es eins hat).
    pub ebene_vorab: i32,
    /// Das nächste neue Fenster entsteht minimiert ([`crate::sys::fenster_vorab`]).
    pub(crate) verborgen_vorab: bool,
    /// Sein Fenster darf gehen, solange es minimiert ist und Speicher fehlt
    /// ([`crate::sys::fenster_entbehrlich`]).
    pub(crate) entbehrlich: bool,
    /// Menü oder Karte, die ein Tipp daneben schliesst ([`crate::sys::klappe`]).
    pub klappe: bool,
    /// Z154: „Schliessen“ gedrückt (1/100 s), siehe [`schliesst`].
    pub zu_ab: Option<u32>,
    /// Z129: nimmt die Finger einzeln entgegen ([`crate::sys::finger_selbst`]),
    /// statt Klicks zu bekommen; noch nicht abgeholte Ereignisse
    pub finger_selbst: bool,
    pub finger: VecDeque<Finger>,
    /// Es kamen Finger, und was sie bedeuten, steht noch nicht fest (bis
    /// [`crate::sys::finger_holen`] nichts mehr liefert)
    pub finger_offen: bool,
    /// Faden gestartet (ns) – bis zum ersten fertigen Bild, für [`MESSEN`]
    pub geboren: Option<u64>,
    /// dabei nur einen Teil (12.3)
    pub teilweise: bool,
    /// … und zwar mitten in einem ganzen: Dessen Ende zählt.
    pub(crate) innen: bool,
    /// Zuletzt gesehenes Bild der Anzeige ([`crate::sys::warte_bild`]).
    pub(crate) bild_gesehen: u32,
    /// Seit wann der Bildschirm das Fenster am Stück zurückhält (ns).
    /// Höchstens [`NEUZEICHNEN_HALTEN_NS`], dann zeigt ein Bild den Stand –
    /// ein Programm, das ohne Pause neu zeichnet (12.2, gleich wieder
    /// 12.1), stünde sonst still (Review Q2). (Beginn, letzte Prüfung):
    /// eine Lücke von über 50 ms zwischen zwei Prüfungen beginnt neu.
    pub gehalten_seit: Option<(u64, u64)>,
    /// Fertig gezeichnet (12.2), aber noch auf keinem Bild des Displays: So
    /// lange beginnt das nächste Neuzeichnen nicht.
    pub ungezeigt: bool,
    /// Z81: Das Fenster zeigt eine Liste mit Bildlauf; der zweite Wert
    /// sammelt während des Neuzeichnens. Nur dort rollt der Inhalt nach
    /// einem Wisch aus – wo Wischen eine Geste ist (Blättern, Lenken,
    /// Entsperren), stören die nachlaufenden Schritte.
    pub rollt: (bool, bool),
    /// Rollt immer aus (Browser: eigene Bildlaufleisten).
    pub schwung: bool,
    /// Wischschritte, seit das Programm zuletzt etwas gemalt hat: Steht seine
    /// Seite (sie passt ganz ins Fenster oder ist am Ende), hält ein Finger
    /// nichts an, sein Tipp gilt ([`Welt::rollt_ins_leere`]).
    pub rad_umsonst: u8,
    /// Z81: letzter Knopfdruck, dessen Folgen noch nicht gezeichnet sind
    /// (ns), und der Weg des nächsten Übergangs (`sys::uebergang`).
    pub knopf_um: Option<u64>,
    pub uebergang: i32,
    /// 12.1 nach einem Tipp (wann, wann der Tipp war): Vor dem ersten Strich
    /// geht das alte Bild zur Seite ([`crate::abgang`]).
    pub abgang_offen: Option<(u64, u64)>,
    /// Seit wann (ns) sein neues Fenster leer dasteht, während es zum ersten
    /// Mal malt, und der letzte Tipp hinein (wo auf dem Schirm, wann); siehe
    /// [`crate::startbild`].
    pub(crate) grund_seit: Option<u64>,
    pub(crate) tipp_offen: Option<((i32, i32), u64)>,
    /// Dieses leere Fenster steht darin schon ([`crate::sys::fenster_voraus`]).
    pub(crate) voraus: Option<crate::vorrat::Fertig>,
    /// Was darin vielleicht gleich bleibt (`sys::wie_vorher`).
    pub stuecke: crate::abgang::Stuecke,
    /// Was sich darin zur Seite blättern lässt, und um wie viele Seiten es das
    /// soll ([`crate::blaettern`]).
    pub blatt: Option<crate::blaettern::Blatt>,
    pub blaettern: i32,
    pub(crate) blatt_gesucht: Option<crate::blaettern::Blatt>,
    pub(crate) inhalt: Option<std::sync::Arc<crate::blaettern::Inhalt>>,
    /// So viele leere Fenster auf Vorrat brauchte es nicht ([`crate::vorrat`]).
    pub vorrat_umsonst: u8,
    /// Seine Knöpfe öffnen Programme (Desktop, Startmenü): Dann liegt deren
    /// leeres Fenster auf Vorrat ([`crate::vorrat`]).
    pub startet: bool,
    pub maus_ev: bool,
    /// Ereignis-Bits wie Funktion 37.3 (8–10 gedrückt, 16–18 losgelassen,
    /// 15/23 Rollen) – je Faden, nur für Mausereignisse, die er auch bekommt:
    /// ein kurzes Tippen geht nicht verloren, wenn das Programm den Zustand
    /// erst nach dem Loslassen liest, und Tippen auf die Bildschirmtastatur
    /// zählt nicht als Klick ins Fenster darunter.
    pub maus_ereignisse: u32,
    /// … was davon noch kein Ereignis 6 gemeldet hat. (Ein Programm, das sie
    /// nie liest, bekam sonst vor jedem Knopf wieder ein Ereignis 6, und
    /// solange seine Liste etwas zu zeichnen hatte, den Knopf nie.)
    pub maus_neu: u32,
    /// Bildschirmlage und Tasten des Drückens (ESP32-OS, B8), das älteste
    /// zuerst: wer Zustand und Lage nur abfragt, sieht beim Ziehen sonst schon
    /// die spätere Lage – Text markieren begänne an der falschen Stelle. Und
    /// tippt jemand zweimal, während das Programm noch zeichnet, gelten beide
    /// ([`FadenZ::druck_holen`]).
    druck_lagen: [Option<(i32, i32, u32)>; 4],
    /// So viele davon hat [`FadenZ::maus_lesen`] schon gemeldet.
    druck_gemeldet: usize,
    /// Hat er ein Drücken bekommen, zu dem das Loslassen noch fehlt?
    hat_druck: bool,
    pub hg_ev: bool,
    pub ipc_ev: bool,
    pub netz_ev: bool,
    pub tasten_modus: u32,
    pub scroll: (i32, i32),
    /// Z95: Weg in Bildpunkten, für Programme, die so genau rollen
    /// (`sys::rollen` einmal gerufen), sonst der Rest bis zum nächsten Schritt
    pub scroll_px: (i32, i32),
    /// Dort (x auf dem Schirm) lag der Zeiger dabei
    pub scroll_x: i32,
    pub px_rollen: bool,
    /// H6: Listen des Fensters, die der Kern selbst rollen kann, und
    /// (welche, Versatz), wenn das Programm nach einem Abbruch neu zeichnen
    /// soll ([`crate::rollflaeche`])
    pub(crate) sichten: Vec<crate::rollflaeche::Gemeldet>,
    /// Untere Ecken des Rahmens über einer Seite, die bis dorthin reicht
    pub(crate) ecken: crate::aufsatz::Fensterecken,
    pub(crate) lage_offen: Option<(u32, i32)>,
    /// Seit wann hier niemand mehr zeichnet (ns), wann es sich wieder lohnt,
    /// für das Rollen vorzuarbeiten, und wie oft es umsonst war
    /// ([`Welt::rolle_vorbereiten`])
    pub(crate) still_ab: u64,
    pub(crate) bereit_ab: u64,
    pub(crate) bereit_umsonst: u8,
    /// H6: Sein Inhalt ist ein fertiges Bild, das der Kern selbst schieben
    /// kann ([`crate::schau`])
    pub(crate) schau: Option<crate::schau::Gemeldet>,
    /// Z110: zählt die Wische (jeder neu aufgesetzte Finger)
    pub wisch_nr: u32,
    /// Zoom-Geste (zwei Finger): Faktor in Tausendstel seit letztem Abholen
    /// und Mittelpunkt (ESP32-OS-Erweiterung).
    pub zoom: (u32, i32, i32),
    /// Wartet das Programm gerade auf ein Ereignis?
    pub wartet: bool,
    /// Programm bleibt im dunklen Design hell (Spiele mit festen Farben).
    pub hell: bool,
    pub fenster: Option<Fenster>,
}

impl FadenZ {
    /// Ebene seines Fensters, auch des nächsten.
    pub(crate) fn ebene(&self) -> i32 {
        self.fenster.as_ref().map_or(self.ebene_vorab, |f| f.ebene)
    }

    /// Hat sein Programm etwas zu tun, das nicht warten soll?
    pub(crate) fn wartet_etwas(&self) -> bool {
        self.redraw || !self.tasten.is_empty() || !self.gedrueckte_knoepfe.is_empty() || self.maus_ev && self.maske & 32 != 0
    }

    /// Was die Maustasten seit dem letzten Mal taten (37.3). Ein Drücken, das
    /// da schon gemeldet war und das niemand abgeholt hat, wollte das Programm
    /// nicht.
    pub(crate) fn maus_lesen(&mut self) -> u32 {
        let alt = self.druck_gemeldet;
        self.druck_lagen[..alt].fill(None);
        self.druck_lagen.rotate_left(alt);
        self.druck_gemeldet = self.druck_lagen.iter().flatten().count();
        self.maus_neu = 0;
        core::mem::take(&mut self.maus_ereignisse)
    }

    /// Das älteste gemeldete Drücken, das noch niemand abgeholt hat (ein noch
    /// nicht gemeldetes gehört nicht zu dem, was das Programm gelesen hat).
    /// Kam danach noch eines, meldet es sich gleich als neues Ereignis;
    /// `unten`: Tasten, die jetzt gedrückt sind (die übrigen sind schon wieder
    /// los).
    pub(crate) fn druck_holen(&mut self, unten: u32) -> Option<(i32, i32)> {
        if core::mem::take(&mut self.druck_gemeldet) == 0 {
            return None;
        }
        let (x, y, _) = self.druck_lagen[0].take()?;
        self.druck_lagen.rotate_left(1);
        if let Some((_, _, t)) = self.druck_lagen[0] {
            let unten = if self.druck_lagen[1].is_some() { 0 } else { unten };
            self.maus_ev = true;
            let dazu = t << 8 | (t & !unten) << 16;
            self.maus_ereignisse |= dazu;
            self.maus_neu |= dazu;
        }
        Some((x, y))
    }

    /// Knopfdruck für das Programm (`id << 8`); ist es zu langsam, geht er
    /// verloren.
    pub(crate) fn knopf_melden(&mut self, wert: u32) {
        if self.gedrueckte_knoepfe.len() < KNOPF_PUFFER {
            self.gedrueckte_knoepfe.push_back(wert);
        }
        if wert >> 8 == 1 {
            self.zu_ab = Some(crate::zeit::hundertstel());
        }
    }
}

/// Z129: Finger `nr` (0 oder 1) setzt auf, bewegt sich oder geht weg; Lage im
/// Fenster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finger {
    pub nr: usize,
    pub was: FingerArt,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FingerArt {
    Auf,
    Bewegt,
    Zu,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Maus {
    pub x: i32,
    pub y: i32,
    pub tasten: u32,
}

pub struct Welt {
    /// Beim Zeichnen in Kacheln: Fensterbilder (Slot, Adresse), die für das
    /// ganze Bild gesperrt sind – sonst warteten die beiden Kerne aufeinander.
    pub(crate) fest: Vec<(usize, usize)>,
    pub w: i32,
    pub h: i32,
    /// links, oben, rechts, unten (inklusiv, Funktion 48.5).
    pub arbeitsflaeche: (i32, i32, i32, i32),
    pub skin: Skin,
    pub farben: [u32; 10],
    /// Index = Slot; 0 unbenutzt, 1 = IDLE.
    pub slots: Vec<Option<FadenZ>>,
    /// Slots mit Fenster, unten → oben.
    pub stapel: Vec<usize>,
    pub(crate) direkt_redraw_aktiv: bool,
    app_zeichenpuffer: Option<core::cell::RefCell<AppZeichenpuffer>>,
    pub(crate) direkt_ziel: Option<DirektZiel>,
    pub(crate) direkt_ziel_benoetigt: bool,
    pub(crate) einzelbild: Option<Einzelbild>,
    direkt_hintergrund_schaden: Vec<Clip>,
    pub maus: Maus,
    /// Gedrückter Knopf: (Slot, Kennung, Tasten, Rechteck im Fenster beim
    /// Drücken). Q2.3: Beim Loslassen zählt dieses Rechteck – nicht die
    /// Knopfliste von jetzt: zeichnete das Programm dazwischen neu (12.1
    /// löscht seine Knöpfe), ging der Klick verloren (Taskleiste beim
    /// schnellen Auf und Zu des Startmenüs: 18 von 20 Tipps kamen an).
    pub(crate) druck: Option<(usize, u32, u32, (i32, i32, i32, i32))>,
    /// Slot des Menüs, dem der laufende Druck allein gilt (siehe
    /// [`Welt::neben_klappe`]).
    nur_klappe: Option<usize>,
    /// Letzter Tipp (Zeit), solange noch kein Fenster darauf neu gezeichnet hat,
    /// und die gesammelten Zeiten – nur mit [`MESSEN`]
    tipp_um: Option<u64>,
    dauern: Vec<Dauer>,
    pub hintergrund: u32,
    pub hintergrund_bild: Option<Puffer>,
    /// Hintergrundbild (Funktion 15): Grösse, Daten BGR, Modus 1 kacheln / 2 strecken.
    pub hg_groesse: (u32, u32),
    pub hg_daten: Vec<u8>,
    pub hg_modus: u32,
    /// Zuletzt neu gezeichneter Hintergrundbereich (15.8).
    pub hg_zuletzt: Clip,
    /// Geänderte Bildschirmbereiche seit dem letzten Zusammensetzen.
    pub schmutz: Vec<Clip>,
    /// Z75: zählt jede Änderung am Bild (läuft über) – für Mitleser, die
    /// `schmutz` nicht leeren dürfen ([`crate::sys::mitlesen`]).
    pub aenderungen: u32,
    /// Wann die Ausgabe zuletzt nachgesehen hat (ns), und ob ein Programm
    /// darauf wartet, dass sie sein fertiges Bild nimmt
    pub(crate) nachgesehen: u64,
    pub(crate) wartet_aufs_zeigen: bool,
    /// Faden, dessen Textfeld den Eingabefokus hat (Bildschirmtastatur, D8).
    pub textfokus: Option<u32>,
    /// S1: Faden, der bei jeder Änderung der Fensterliste sofort ein
    /// Neuzeichnen-Ereignis bekommt (Taskleiste; vorher fragte sie alle
    /// 500 ms ab – der Eintrag kam eine halbe Sekunde nach dem Fenster).
    pub listen_beobachter: Option<u32>,
    /// Diese Rahmen zeichnet er ([`Welt::rahmen_abgeben`]).
    pub(crate) rahmen_liste: [Option<usize>; 2],
    /// Lage des fokussierten Textfelds (Bildschirm) – Tastatur weicht aus.
    pub textfeld: Option<Clip>,
    /// Bildschirmtastatur von Hand ein/aus (None = automatisch nach Fokus).
    pub tastatur_manuell: Option<bool>,
    /// Touchpad-Modus: Zeiger sichtbar, Finger bewegt ihn relativ.
    pub touchpad: bool,
    /// Z81: Knopf unter dem Finger, leuchtet kurz auf.
    leuchten: Option<Leuchten>,
    /// Z100: Der Finger zieht vom linken Rand herein: (y, Weg)
    zurueckgeste: Option<(i32, i32)>,
    /// Fenster am Finger: Sein Programm malt erst danach neu, sonst bliebe es
    /// so lange stehen.
    gezogen: Option<Zug>,
    /// Fenster, auf dem zuletzt ein Finger aufsetzte ([`ANDERES`])
    beruehrt: Option<usize>,
    /// Z81: Fenster, das gerade erscheint.
    einblenden: Option<Einblenden>,
    /// Z81: alte Bilder, die gerade verschwinden ([`crate::abgang`]).
    pub(crate) abgaenge: Vec<crate::abgang::Abgang>,
    /// Verkleinerte Fenster unterwegs (App-Übersicht).
    pub(crate) karten: Option<crate::vorschau::Karten>,
    pub(crate) kartenbilder: crate::vorschau::Kartenbilder,
    /// H6: Der Inhalt, der gerade rollt.
    pub(crate) rolle: Option<Box<crate::rollflaeche::Rolle>>,
    pub(crate) schau: Option<Box<crate::schau::Schau>>,
    /// Die Seiten, die gerade zur Seite wandern.
    pub(crate) blaetterer: Option<Box<crate::blaettern::Blaetterer>>,
    /// Geladene Zeiger (37.4): Index + 1 = Griff; (Besitzer-TID, Bild).
    pub zeiger: Vec<Option<(u32, crate::zeiger::Zeigerbild)>>,
    pub pfeil: crate::zeiger::Zeigerbild,
}

/// S1: Zeitpunkt der letzten Änderung der Fensterliste (ms seit Start,
/// ungerade = gesetzt); die Taskleiste misst damit, wie spät ihr Eintrag
/// kommt. 32 Bit (RISC-V-32 ohne 64-Bit-Atomics).
pub static LISTE_GEAENDERT_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Zählt, wenn sich etwas ändert, wovon das Zeichnen in ein Fenster abhängt
/// (Lage, Grösse, Bild, Stil, Ebene, Skin) – für [`crate::pinsel`].
static LAGE_STAND: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub(crate) fn lage_stand() -> u32 {
    LAGE_STAND.load(core::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn lage_neu() {
    LAGE_STAND.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

static WELT: Mutex<Option<Welt>> = Mutex::new(None);
static WECKER: Condvar = Condvar::new();

pub struct DirektZielSitzung {
    offen: core::cell::Cell<bool>,
    seit_ns: u64,
}

pub enum DirektAbschluss {
    Warten(Vec<u32>),
    Fertig { geaendert: bool, fenster: bool, warnungen: Vec<u32> },
}

impl DirektZielSitzung {
    /// Prüft Redraws und trennt das Ziel unter derselben Sperre, bevor ein
    /// vollständiges Bild zur Präsentation freigegeben wird.
    pub fn abschliessen(&self, jetzt_ns: u64, fenster_gesehen: bool) -> Result<DirektAbschluss, DirektZeichenfehler> {
        if !self.offen.get() { return Err(DirektZeichenfehler::KeinZiel); }
        crate::prozess::kern_abschnitt(|| mit_welt(|w| {
            let (warten, warnungen, grenze) = w.direkt_redraw_status_mit_grenze(jetzt_ns);
            if warten && jetzt_ns.saturating_sub(self.seit_ns) < grenze {
                return Ok(DirektAbschluss::Warten(warnungen));
            }
            let fenster = w.slots.iter().flatten().any(|fz| fz.fenster.as_ref().is_some_and(|f| !f.minimiert));
            let geaendert = !w.schmutz.is_empty() && (fenster_gesehen || fenster);
            if geaendert {
                let ziel = w.direkt_ziel.ok_or(DirektZeichenfehler::KeinZiel)?;
                // SAFETY: this session's borrowed target is protected by the world mutex.
                let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
                w.direkt_hintergrund_erneuern(pixel, ziel.flip)?;
                w.schmutz.clear();
            }
            w.direkt_ziel = None;
            self.offen.set(false);
            Ok(DirektAbschluss::Fertig { geaendert, fenster, warnungen })
        }))
    }
}

impl Drop for DirektZielSitzung {
    fn drop(&mut self) {
        if self.offen.get() {
            crate::prozess::kern_abschnitt(|| mit_welt(|w| {
                w.direkt_ziel = None;
                w.alles();
            }));
        }
        wecken();
    }
}

/// Leihgabe einer exklusiven Panelfläche für die Dauer von `f`.
/// `f` läuft ohne Welt-Sperre; wartende Zeichenaufrufe werden geweckt.
pub fn mit_direkt_ziel<R>(pixel: &mut [u16], flip: bool, f: impl FnOnce(&DirektZielSitzung) -> R) -> Result<R, DirektZielFehler> {
    let seit_ns = crate::zeit::nanos();
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        if !w.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        if w.direkt_ziel.is_some() { return Err(DirektZielFehler::BereitsBelegt); }
        let breite = usize::try_from(w.w).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        let hoehe = usize::try_from(w.h).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        if breite == 0 || hoehe == 0 || breite.checked_mul(hoehe) != Some(pixel.len()) {
            return Err(DirektZielFehler::UngueltigeFlaeche);
        }
        let ptr = core::ptr::NonNull::new(pixel.as_mut_ptr()).ok_or(DirektZielFehler::UngueltigeFlaeche)?;
        w.app_zeichenpuffer_verwerfen();
        w.direkt_ziel = Some(DirektZiel { ptr, len: pixel.len(), flip });
        w.direkt_ziel_benoetigt = false;
        Ok(())
    }))?;
    let guard = DirektZielSitzung { offen: core::cell::Cell::new(true), seit_ns };
    wecken();
    let ergebnis = f(&guard);
    drop(guard);
    Ok(ergebnis)
}

/// Serializes a display handoff against kernel framebuffer users. No drawing
/// target may be exposed; `f` must not reenter the world mutex. Interrupts stay enabled.
pub fn mit_direkt_wechsel<R>(f: impl FnOnce() -> R) -> Result<R, DirektZielFehler> {
    crate::prozess::kern_abschnitt(|| {
        let guard = welt();
        let w = guard.as_ref().ok_or(DirektZielFehler::NichtAktiv)?;
        if !w.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        if w.direkt_ziel.is_some() { return Err(DirektZielFehler::BereitsBelegt); }
        Ok(f())
    })
}

/// Keeps an experimental single-framebuffer target registered until dropped.
pub struct EinzelbildWache {
    _privat: (),
}

impl Drop for EinzelbildWache {
    fn drop(&mut self) {
        crate::prozess::kern_abschnitt(|| mit_welt(|w| {
            w.einzelbild = None;
            w.alles();
        }));
    }
}

/// Register a panel framebuffer for targeted in-place drawing.
///
/// # Safety
/// The framebuffer must stay allocated until the returned guard is dropped.
/// All CPU access to its pixels must be serialized by the world mutex.
pub unsafe fn einzelbild_installieren(
    ptr: *mut u16, len: usize, flip: bool,
) -> Result<EinzelbildWache, DirektZielFehler> {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        if w.einzelbild.is_some() || w.direkt_redraw_aktiv {
            return Err(DirektZielFehler::BereitsBelegt);
        }
        let expected = usize::try_from(w.w).ok().and_then(|width|
            usize::try_from(w.h).ok().and_then(|height| width.checked_mul(height)));
        let ptr = core::ptr::NonNull::new(ptr).ok_or(DirektZielFehler::UngueltigeFlaeche)?;
        if expected != Some(len) || len == 0 || !ptr.as_ptr().is_aligned() {
            return Err(DirektZielFehler::UngueltigeFlaeche);
        }
        w.einzelbild = Some(Einzelbild { ziel: DirektZiel { ptr, len, flip }, besitzer: None, geaendert: false });
        w.alles();
        Ok(EinzelbildWache { _privat: () })
    }))
}

/// Repariert Hintergrundschäden auf dem aktuell ausgeliehenen Ziel.
pub fn direkt_hintergrund_aktualisieren() -> Result<Clip, DirektZeichenfehler> {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        let ziel = w.direkt_ziel.ok_or(DirektZeichenfehler::KeinZiel)?;
        // SAFETY: the target is exclusively borrowed for the scoped call;
        // access and removal are serialized by the world mutex.
        let pixel = unsafe { core::slice::from_raw_parts_mut(ziel.ptr.as_ptr(), ziel.len) };
        w.direkt_hintergrund_erneuern(pixel, ziel.flip)
    }))
}
/// Solange ein Faden malt, hält er die Sperre seines Fensterbilds. Fragt er
/// dabei die Fensterwelt, wartet er womöglich auf jemanden, der mit der Welt
/// in der Hand auf dieses Bild wartet: Beide stehen für immer. Am Gerät ist
/// das sehr selten, darum fällt es hier jedes Mal auf (Tests am PC).
#[cfg(not(target_os = "espidf"))]
pub(crate) struct Malt(());

#[cfg(not(target_os = "espidf"))]
thread_local! {
    static MALT: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

#[cfg(not(target_os = "espidf"))]
impl Malt {
    pub(crate) fn neu() -> Malt {
        MALT.set(true);
        Malt(())
    }
}

#[cfg(not(target_os = "espidf"))]
impl Drop for Malt {
    fn drop(&mut self) {
        MALT.set(false);
    }
}

/// Die gesperrte Welt ([`welt`]).
pub(crate) struct Weltsperre(Option<MutexGuard<'static, Option<Welt>>>);

impl core::ops::Deref for Weltsperre {
    type Target = Option<Welt>;
    #[inline]
    fn deref(&self) -> &Option<Welt> {
        self.0.as_deref().unwrap_or(&None)
    }
}

impl core::ops::DerefMut for Weltsperre {
    #[inline]
    fn deref_mut(&mut self) -> &mut Option<Welt> {
        // (leer ist sie nur in `Drop` und `warten`)
        self.0.as_deref_mut().expect("Weltsperre")
    }
}

impl Drop for Weltsperre {
    fn drop(&mut self) {
        drop(self.0.take());
        vorrang_zurueck();
    }
}

impl Weltsperre {
    /// Bis zu `ms` warten, dass `auf` ruft, und sie so lange loslassen.
    pub(crate) fn warten(mut self, auf: &Condvar, ms: u64) -> Weltsperre {
        let g = self.0.take().map(|g| auf.wait_timeout(g, std::time::Duration::from_millis(ms)).unwrap_or_else(|e| e.into_inner()).0);
        // (leer; `Drop` gäbe den Vorrang zurück, während `g` die Welt hält)
        core::mem::forget(self);
        Weltsperre(g)
    }
}

/// K363: Wartet die Bildausgabe auf die Welt, leiht FreeRTOS dem Programm, das
/// sie hält, seinen Vorrang und nimmt ihn erst zurück, wenn es gar keine Sperre
/// mehr hält. Wer eben zu malen beginnt, hält aber schon sein Bild, 20 ms und
/// länger: Am Waveshare wechselte sich der Kalender so jede ms mit der Ausgabe
/// ab, und ein Bild brauchte 24 statt 13 ms. Dies gibt den Vorrang gleich
/// zurück; true: Es war einer geliehen.
pub static VORRANG_ZURUECK: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();
/// Hat seither jemand auf die Welt gewartet?
static GELIEHEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn vorrang_zurueck() {
    use core::sync::atomic::Ordering::Relaxed;
    if !GELIEHEN.load(Relaxed) {
        return;
    }
    // (vorher: Wer eben zu warten beginnt, setzt es gleich wieder)
    GELIEHEN.store(false, Relaxed);
    if !VORRANG_ZURUECK.get().is_some_and(|zurueck| zurueck()) {
        GELIEHEN.store(true, Relaxed);
    }
}

#[track_caller]
pub(crate) fn welt() -> Weltsperre {
    use core::sync::atomic::Ordering::Relaxed;
    let ort = core::panic::Location::caller();
    #[cfg(not(target_os = "espidf"))]
    assert!(!MALT.get() || std::thread::panicking(), "beim Malen nach der Fensterwelt gefragt");
    let sperren = || match WELT.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            WARTENDE.fetch_add(1, Relaxed);
            GELIEHEN.store(true, Relaxed);
            let g = WELT.lock().unwrap_or_else(|e| e.into_inner());
            WARTENDE.fetch_sub(1, Relaxed);
            g
        }
    };
    if !MESSEN.load(Relaxed) {
        return Weltsperre(Some(sperren()));
    }
    let ich = crate::prozess::eigene_tid().unwrap_or(0);
    let (halter, dort, t0) = (HALTER.load(Relaxed), HALTER_ORT.load(Relaxed), crate::zeit::nanos());
    let g = sperren();
    let us = (crate::zeit::nanos().saturating_sub(t0) / 1000) as u32;
    HALTER.store(ich, Relaxed);
    HALTER_ORT.store(core::ptr::from_ref(ort).cast_mut(), Relaxed);
    warten_merken(ich, halter, dort, us);
    Weltsperre(Some(g))
}

/// Wie [`welt`], aber ohne zu warten.
pub(crate) fn welt_versuchen() -> Option<MutexGuard<'static, Option<Welt>>> {
    match WELT.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// So viele Fäden warten gerade auf die Welt.
static WARTENDE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Die Bildausgabe hat ein Bild in Arbeit, vom Lesen des Fingers an
/// ([`bild_in_arbeit`]).
static IN_ARBEIT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

pub fn bild_in_arbeit(an: bool) {
    IN_ARBEIT.store(an, core::sync::atomic::Ordering::Relaxed);
}

/// Wer die Welt in vielen Stücken braucht, wartet dazwischen, bis das Bild
/// fertig ist, höchstens bis `bis` (`zeit::nanos`). Die Ausgabe geht für ein
/// Bild mehrmals zur Welt, und jedes Mal käme sonst wieder ein Stück davor (am
/// Waveshare viermal 4 ms).
pub(crate) fn nach_dem_bild(bis: u64) {
    while IN_ARBEIT.load(core::sync::atomic::Ordering::Relaxed) && crate::zeit::nanos() < bis {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Die Bildausgabe lässt wartende Programme vor (ohne die Welt zu halten).
/// Folgt ein langes Bild gleich auf das nächste, nähme sie die Sperre sonst
/// jedes Mal wieder, bevor ein Wartender an der Reihe war: Am Waveshare
/// standen Programme so bis zu 0,7 s.
///
/// Nicht nach jedem langen Bild: Jede Pause geht von dem ab, was die Ausgabe
/// voraus ist, und eine kurze Bewegung aus zehn etwas zu langen Bildern verlor
/// so am Waveshare 6 von 15 ms und am Ende ein Bild (K362). Sondern wenn
/// jemand lange wartet, oder wenn eben ein Bild ausfiel (`ausgefallen`): Bis
/// zum nächsten Bildwechsel ist dann ohnehin Zeit. `lang`: Das Bild hat länger
/// gedauert, als eines steht.
pub fn vortritt(lang: bool, ausgefallen: bool) {
    static SEIT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    let wartet = lang && WARTENDE.load(core::sync::atomic::Ordering::Relaxed) != 0;
    if !vortreten(&SEIT, (crate::zeit::nanos() / 1_000_000) as u32, wartet, ausgefallen) {
        return;
    }
    for _ in 0..2 {
        if WARTENDE.load(core::sync::atomic::Ordering::Relaxed) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Ist es nach diesem Bild so weit? `seit`: Millisekunde, seit der jemand
/// wartet (0: niemand).
fn vortreten(seit: &core::sync::atomic::AtomicU32, jetzt: u32, wartet: bool, ausgefallen: bool) -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    const GEDULD_MS: u32 = 100;
    let jetzt = jetzt | 1;
    let ab = match seit.load(Relaxed) {
        0 => jetzt,
        ab => ab,
    };
    let jetzt_gleich = wartet && (ausgefallen || jetzt.wrapping_sub(ab) >= GEDULD_MS);
    seit.store(if wartet && !jetzt_gleich { ab } else { 0 }, Relaxed);
    jetzt_gleich
}

fn warten_merken(ich: u32, halter: u32, ort: Ort, us: u32) {
    if us >= 1000 {
        let mut l = GEWARTET.lock().unwrap_or_else(|e| e.into_inner());
        let ort = ort as usize;
        if let Some(w) = l.iter_mut().find(|w| w.n == 0 || (w.wer, w.auf, w.ort) == (ich, halter, ort)) {
            *w = Gewartet { wer: ich, auf: halter, ort, n: w.n + 1, summe: w.summe + us, max: w.max.max(us) };
        }
    }
}

/// Bild sperren, wenn gerade niemand hineinzeichnet.
pub(crate) fn wenn_frei(b: &Bild) -> Option<MutexGuard<'_, Puffer>> {
    match b.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// Für Tests: läuft, während der Kern ein Fensterbild in der Hand hat, die
/// Welt aber nicht. Will genau dann jemand den Rahmen neu, geht es nicht.
#[cfg(not(target_os = "espidf"))]
pub static TEST_IM_GRIFF: Mutex<Option<fn()>> = Mutex::new(None);

pub(crate) fn im_griff() {
    #[cfg(not(target_os = "espidf"))]
    {
        let f = *TEST_IM_GRIFF.lock().unwrap_or_else(|e| e.into_inner());
        f.into_iter().for_each(|f| f());
    }
}

/// Für Tests: das Fensterbild von Programm `pid` so lange in der Hand halten,
/// wie es die Bildausgabe oder das Programm selbst täte.
#[cfg(not(target_os = "espidf"))]
pub fn test_halten(pid: u32, dauer: core::time::Duration) {
    let b = mit_welt(|w| w.slots.iter().flatten().filter(|f| f.pid == pid).find_map(|f| f.fenster.as_ref()).map(|f| f.buf.clone()));
    let _bild = b.as_ref().map(|b| b.lock().unwrap_or_else(|e| e.into_inner()));
    std::thread::sleep(dauer);
}

/// Ein Fensterbild, in das niemand schreibt, solange es die Bildausgabe zeigt.
pub(crate) enum Gelesen<'a> {
    Gesperrt(MutexGuard<'a, Puffer>),
    Mit(crate::blaettern::Mitleser<'a>),
}

impl core::ops::Deref for Gelesen<'_> {
    type Target = Puffer;
    fn deref(&self) -> &Puffer {
        match self {
            Gelesen::Gesperrt(p) => p,
            Gelesen::Mit(p) => p,
        }
    }
}

/// … und sein Slot.
pub(crate) type Bildsperre<'a> = (usize, Gelesen<'a>);

/// Die sichtbaren Fensterbilder sperren (Bildausgabe), ohne je zu warten:
/// Dazu kommen die Slots der Fenster, in die gerade jemand zeichnet. Dort
/// bleibt stehen, was zu sehen ist, alles andere bewegt sich weiter.
pub(crate) fn bilder_sperren(bilder: &[(usize, Bild)]) -> (Vec<Bildsperre<'_>>, Vec<usize>) {
    let (mut frei, mut besetzt) = (Vec::with_capacity(bilder.len()), Vec::new());
    for (s, b) in bilder {
        match b.try_lock() {
            Ok(g) => frei.push((*s, Gelesen::Gesperrt(g))),
            Err(std::sync::TryLockError::Poisoned(e)) => frei.push((*s, Gelesen::Gesperrt(e.into_inner()))),
            Err(std::sync::TryLockError::WouldBlock) => match crate::blaettern::mitlesen(b) {
                Some(g) => frei.push((*s, Gelesen::Mit(g))),
                None => besetzt.push(*s),
            },
        }
    }
    (frei, besetzt)
}

/// Ein Fenster am Finger ([`Welt::wird_gezogen`]).
struct Zug {
    slot: usize,
    /// bis dahin wartet sein Programm (ns)
    bis: u64,
    bewegt: bool,
}

/// So lange darf der Finger auf der Titelleiste ruhen, bis das Programm
/// wieder malt.
const ZUG_RUHE_NS: u64 = 1_000_000_000;

/// Alle Fensterbilder sperren und dafür auch warten, aber nie mit einem Bild
/// in der Hand: Die App-Übersicht hält ihres und will eines der anderen.
pub(crate) fn alle_bilder_sperren(bilder: &[(usize, Bild)]) -> Vec<Bildsperre<'_>> {
    loop {
        let (frei, besetzt) = bilder_sperren(bilder);
        let Some((_, b)) = bilder.iter().find(|b| besetzt.contains(&b.0)) else { return frei };
        drop(frei);
        drop(b.lock());
    }
}

/// Eine Stelle im Quelltext (null: keine).
type Ort = *mut core::panic::Location<'static>;

/// Wer hat die Fensterwelt zuletzt gesperrt (Faden, 0 = Bildausgabe) und wo,
/// und wer hat auf wen gewartet (µs). Nur mit [`MESSEN`].
static HALTER: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static HALTER_ORT: core::sync::atomic::AtomicPtr<core::panic::Location<'static>> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
static GEWARTET: Mutex<[Gewartet; 48]> = Mutex::new([Gewartet { wer: 0, auf: 0, ort: 0, n: 0, summe: 0, max: 0 }; 48]);

#[derive(Clone, Copy)]
struct Gewartet {
    wer: u32,
    auf: u32,
    /// Adresse einer [`Ort`]
    ort: usize,
    n: u32,
    summe: u32,
    max: u32,
}

/// Zeilen „wer wartet auf wen“, danach von vorn.
pub fn gewartet_nehmen() -> Vec<String> {
    crate::prozess::ins_programm(crate::prozess::kern_abschnitt(|| {
        let l = core::mem::replace(&mut *GEWARTET.lock().unwrap_or_else(|e| e.into_inner()), [Gewartet { wer: 0, auf: 0, ort: 0, n: 0, summe: 0, max: 0 }; 48]);
        mit_welt(|w| {
            let name = |t: u32| w.slots.iter().flatten().find(|f| f.tid == t).map_or_else(|| if t == 0 { "Ausgabe".to_string() } else { format!("Faden {t}") }, |f| f.name.clone());
            // SAFETY: Die Adresse ist 0 oder die einer `Location`, und die leben ewig
            let ort = |o: usize| unsafe { (o as *const core::panic::Location<'static>).as_ref() }.map_or_else(String::new, |o| format!(" in {}:{}", o.file().rsplit(['/', '\\']).next().unwrap_or(""), o.line()));
            let warten = l.iter().filter(|w| w.n > 0).map(|w| format!("{} auf {}{}: {}x, {} ms, längstens {} ms", name(w.wer), name(w.auf), ort(w.ort), w.n, w.summe / 1000, w.max / 1000));
            warten.chain(crate::rollflaeche::angelegt_nehmen()).collect()
        })
    }))
}

/// Zeiten je Fenster sammeln (Autopilot `!zeiten`): wie lange ein Neuzeichnen
/// dauert und wie lange ein Tipp braucht, bis ein Fenster darauf fertig ist.
pub static MESSEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Z122: zählt jeden Druck und jedes Loslassen, egal wo – woran die
/// Taskleiste merkt, dass eine Weile niemand etwas tut.
pub static BERUEHRT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Gesammelte Zeiten einer Art (µs).
pub struct Dauer {
    name: String,
    /// "ganz", "teil", "tipp"; Programmstart bis zum Beginn des ersten
    /// Bildes ("anlauf") und bis es fertig ist ("start")
    art: &'static str,
    n: u32,
    summe: u64,
    max: u32,
}

/// Zeilen „Name Art: n-mal, Mittel, längstes“, danach von vorn.
pub fn zeiten_nehmen() -> Vec<String> {
    crate::prozess::ins_programm(crate::prozess::kern_abschnitt(|| {
        mit_welt(|w| core::mem::take(&mut w.dauern).iter().map(|d| format!("{} {}: {}x, im Mittel {} ms, längstens {} ms", d.name, d.art, d.n, d.summe / u64::from(d.n.max(1)) / 1000, d.max / 1000)).collect())
    }))
}

/// Ein geändertes Rechteck auf dem Schirm, samt dem, was der Massstab daran
/// verschiebt: Ist er krumm, liegt der Inhalt eines Fensters in dessen Raster
/// und beginnt bis zu einen Gerätepunkt früher.
pub(crate) fn schmutz_rand(c: Clip) -> Clip {
    let ab = i32::from(crate::mass::display().viertel() % 4 != 0);
    Clip { x0: c.x0.saturating_sub(ab), y0: c.y0.saturating_sub(ab), ..c }
}

impl Welt {
    /// Fenster in Slot `s` ist fertig neu gezeichnet (Beginn `ab`).
    pub(crate) fn dauer_merken(&mut self, s: usize, ab: Option<u64>, teil: bool, jetzt: u64) {
        if !MESSEN.load(core::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(name) = self.slots[s].as_ref().map(|f| f.name.clone()) else { return };
        let tipp = self.tipp_um.take().map(|t| ("tipp", t, jetzt));
        let geboren = self.slots[s].as_mut().filter(|f| f.fenster.is_some()).and_then(|f| f.geboren.take());
        let start = geboren.into_iter().flat_map(|g| [("anlauf", g, ab.unwrap_or(jetzt)), ("start", g, jetzt)]);
        for (art, t, bis) in ab.map(|t| (if teil { "teil" } else { "ganz" }, t, jetzt)).into_iter().chain(tipp).chain(start) {
            let us = (bis.saturating_sub(t) / 1000) as u32;
            if let Some(d) = self.dauern.iter_mut().find(|d| d.name == name && d.art == art) {
                (d.n, d.summe, d.max) = (d.n + 1, d.summe + u64::from(us), d.max.max(us));
            } else if self.dauern.len() < 64 {
                self.dauern.push(Dauer { name: name.clone(), art, n: 1, summe: u64::from(us), max: us });
            }
        }
    }
}

/// M6 (Speicherwacht): Bytes aller Fensterpuffer und Zahl der Fenster.
pub fn fensterpuffer() -> (usize, usize) {
    fensterstatistik_wo(|_| true)
}

/// Fensterpuffer nach Speicheradresse filtern (Nutzdaten, ohne Heap-Overhead).
pub fn fensterpuffer_wo(zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| {
        let (bytes, count) = w.slots.iter().flatten().filter_map(|fz| fz.fenster.as_ref())
            .fold((0, 0), |(bytes, count), f| {
                let p = f.bild();
                let gepackt = f.gepackt.as_ref().map_or(0, |g| g.bytes_wo(&zaehlen));
                let pixel = if p.px.is_empty() || !zaehlen(p.px.as_ptr().cast()) { 0 } else { p.px.len() * 2 };
                (bytes + gepackt + pixel, count + usize::from(gepackt + pixel != 0))
            });
        (bytes + w.app_zeichenpuffer_bytes(&zaehlen), count)
    }))
}

/// Gefilterte Pixelbytes und Gesamtzahl aller Fenster, auch ohne Pixelpuffer.
pub fn fensterstatistik_wo(zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| w.fensterstatistik_wo(zaehlen)))
}

impl Welt {
    /// Gefilterte Pixelbytes und Gesamtzahl aller Fenster, auch ohne Pixelpuffer.
    pub fn fensterstatistik_wo(&self, zaehlen: impl Fn(*const u8) -> bool) -> (usize, usize) {
        let (bytes, count) = self.slots.iter().flatten().filter_map(|f| f.fenster.as_ref())
            .fold((0, 0), |(bytes, anzahl), f| {
                let p = f.bild();
                let n = p.px.len();
                let pixels = if n != 0 && zaehlen(p.px.as_ptr().cast()) { n * 2 } else { 0 };
                (bytes + pixels + f.gepackt.as_ref().map_or(0, |g| g.bytes_wo(&zaehlen)), anzahl + 1)
            });
        (bytes + self.app_zeichenpuffer_bytes(&zaehlen), count)
    }

    fn app_zeichenpuffer_bytes(&self, zaehlen: &impl Fn(*const u8) -> bool) -> usize {
        self.app_zeichenpuffer.as_ref().map_or(0, |puffer| {
            let puffer = puffer.borrow();
            if zaehlen(puffer.bild.px.as_ptr().cast()) { puffer.bild.px.len() * 2 } else { 0 }
        })
    }
}

/// Führt `f` mit der Welt aus (legt sie bei Bedarf an, 640 Punkte breit).
#[track_caller]
pub fn mit_welt<R>(f: impl FnOnce(&mut Welt) -> R) -> R {
    let mut g = welt();
    let w = g.get_or_insert_with(|| Welt::neu(640, hoehe()));
    f(w)
}

/// Z81: Bildschirm-Mitte des Knopfs `id` im obersten Fenster des Programms
/// `name`; None, wenn er gerade nicht da ist (Tests, Autopilot).
pub fn knopf_mitte(name: &str, id: u32) -> Option<(i32, i32)> {
    let pids: Vec<u32> = crate::prozess::liste().iter().filter(|p| p.name == name && !p.endet).map(|p| p.pid).collect();
    mit_welt(|w| {
        w.stapel.iter().rev().find_map(|s| {
            let fz = w.slots.get(*s)?.as_ref()?;
            let f = fz.fenster.as_ref().filter(|f| pids.contains(&fz.pid) && !f.minimiert)?;
            let k = f.knoepfe.iter().find(|k| !k.system && k.id == id)?;
            Some((f.x + k.x + k.w / 2, f.y + k.y + k.h / 2))
        })
    })
}

/// Liegt bei (x, y) ein Knopf des Programms `name`? (Taskleiste: der Platz
/// zwischen den Kapseln ist keiner.)
pub fn auf_knopf(name: &str, x: i32, y: i32) -> bool {
    mit_welt(|w| w.slots.iter().flatten().filter(|fz| fz.name == name).filter_map(|fz| fz.fenster.as_ref()).any(|f| knopf_bei(f, x - f.x, y - f.y).is_some()))
}

/// ESP32-OS (Z85): Druck auf den Knopf `id` des Programms `name`, auch wenn
/// sein Fenster minimiert ist (Glas-Insel: Pause, nächster Titel). false ohne
/// Fenster.
pub fn knopf_druecken(name: &str, id: u32) -> bool {
    knopf_schicken(id, |_, f| f.name == name)
}

/// Wie [`knopf_druecken`] für das Fenster in `slot` (Z86: Schliessen aus der
/// App-Übersicht).
pub fn knopf_druecken_in(slot: usize, id: u32) -> bool {
    knopf_schicken(id, |s, _| s == slot)
}

/// Hat das Programm `pid` einen Knopfdruck noch nicht abgeholt? (Es rechnet
/// lange oder hängt.)
pub fn knopf_wartet(pid: u32) -> bool {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| w.slots.iter().flatten().any(|f| f.pid == pid && !f.gedrueckte_knoepfe.is_empty())))
}

fn knopf_schicken(id: u32, welcher: impl Fn(usize, &FadenZ) -> bool) -> bool {
    let da = crate::prozess::kern_abschnitt(|| {
        mit_welt(|w| {
            let Some(f) = w.slots.iter_mut().enumerate().filter_map(|(i, f)| Some((i, f.as_mut()?))).find(|(i, f)| f.fenster.is_some() && welcher(*i, f)).map(|f| f.1) else { return false };
            f.knopf_melden(id << 8);
            true
        })
    });
    wecken();
    da
}

/// Z154: Schliesst sich das Fenster gerade (Kreuz vor weniger als 2 s, keine
/// Rückfrage offen)? Es nach vorn zu holen zeigte nur noch sein Ende.
pub fn schliesst(slot: usize) -> bool {
    crate::prozess::kern_abschnitt(|| {
        mit_welt(|w| {
            let Some(f) = w.slots.get(slot).and_then(|f| f.as_ref()) else { return true };
            f.zu_ab.is_some_and(|t| crate::zeit::hundertstel().wrapping_sub(t) < 200) && !w.slots.iter().flatten().any(|g| g.pid == f.pid && g.rueckfrage && g.fenster.is_some())
        })
    })
}

/// Z154: Hatte das Programm `pid` noch kein Fenster (es startet erst)?
pub fn noch_ohne_fenster(pid: u32) -> bool {
    crate::prozess::kern_abschnitt(|| mit_welt(|w| w.slots.iter().flatten().filter(|f| f.pid == pid).all(|f| f.fenster.is_none() && f.zu_ab.is_none())))
}

/// Z81: Die Fenster des Programms `pid` neu zeichnen lassen (Ereignis 1).
pub fn neu_zeichnen(pid: u32) {
    crate::prozess::kern_abschnitt(|| {
        mit_welt(|w| {
            for f in w.slots.iter_mut().flatten().filter(|f| f.pid == pid) {
                f.redraw = true;
            }
        });
    });
    wecken();
}

/// Weckt alle wartenden Fäden (neues Ereignis, Beenden).
pub fn wecken() {
    // Die Bedingungsvariable legt ihren Zustand beim ersten Gebrauch an –
    // immer im System-Heap, nie in dem eines Programms.
    crate::prozess::kern_abschnitt(|| {
        WECKER.notify_all();
        crate::bildtakt::wecken();
    });
}

/// Wartet bis zu `ms` auf eine Änderung (gibt die Sperre frei).
pub(crate) fn schlafen(g: Weltsperre, ms: u64) -> Weltsperre {
    crate::handuhr::legt_sich();
    g.warten(&WECKER, ms)
}

/// Höhe des Bildschirms in logischen Punkten (360, am Guition 384).
static HOEHE: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(360);

pub fn hoehe() -> i32 {
    HOEHE.load(core::sync::atomic::Ordering::Relaxed)
}

/// Bildschirmgrösse (logische Auflösung) festlegen; leert die Welt nicht.
pub fn bildschirm(w: i32, h: i32) {
    HOEHE.store(h, core::sync::atomic::Ordering::Relaxed);
    mit_welt(|x| {
        x.w = w;
        x.h = h;
        x.arbeitsflaeche = (0, 0, w - 1, h - 1);
        x.alles();
    });
}

impl Welt {
    pub fn neu(w: i32, h: i32) -> Welt {
        let mut slots = Vec::new();
        slots.resize_with(2, || None);
        Welt {
            w,
            h,
            arbeitsflaeche: (0, 0, w - 1, h - 1),
            skin: Skin::default(),
            farben: STANDARDFARBEN,
            slots,
            stapel: Vec::new(),
            direkt_redraw_aktiv: false,
            app_zeichenpuffer: None,
            direkt_ziel: None,
            direkt_ziel_benoetigt: false,
            einzelbild: None,
            direkt_hintergrund_schaden: Vec::new(),
            maus: Maus::default(),
            druck: None,
            nur_klappe: None,
            hintergrund: 0x3A6EA5,
            hintergrund_bild: None,
            hg_groesse: (0, 0),
            hg_daten: Vec::new(),
            hg_modus: 2,
            hg_zuletzt: crate::grafik::LEER,
            schmutz: vec![Clip { x0: 0, y0: 0, x1: w, y1: h }],
            aenderungen: 0,
            nachgesehen: 0,
            wartet_aufs_zeigen: false,
            textfokus: None,
            listen_beobachter: None,
            rahmen_liste: [None; 2],
            textfeld: None,
            tastatur_manuell: None,
            touchpad: false,
            leuchten: None,
            zurueckgeste: None,
            gezogen: None,
            beruehrt: None,
            einblenden: None,
            fest: Vec::new(),
            abgaenge: Vec::new(),
            karten: None,
            kartenbilder: (0, Vec::new()),
            rolle: None,
            schau: None,
            blaetterer: None,
            tipp_um: None,
            dauern: Vec::new(),
            zeiger: Vec::new(),
            pfeil: crate::zeiger::pfeil(),
        }
    }

    /// S1: Fensterliste geändert (Fenster neu, zu, aktiv, minimiert, Titel):
    /// den Beobachter (Taskleiste) sofort neu zeichnen lassen.
    pub fn liste_geaendert(&mut self) {
        // S1-Messung: Zeitpunkt (ms) für die Taskleiste
        LISTE_GEAENDERT_MS.store((crate::zeit::nanos() / 1_000_000) as u32 | 1, core::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.listen_beobachter
            && let Some(fz) = self.faden(t)
        {
            fz.redraw = true;
            wecken();
        }
    }

    /// Ganzen Bildschirm neu zusammensetzen.
    pub fn alles(&mut self) {
        self.aenderungen = self.aenderungen.wrapping_add(1);
        crate::glas::merk_geaendert(None);
        self.schmutz.clear();
        let bereich = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.schmutz.push(bereich);
        self.direkt_beschaedigt(bereich);
    }

    /// Es gibt etwas Neues zu zeigen.
    pub(crate) fn geaendert(&mut self) {
        crate::glas::merk_geaendert(None);
        self.geaendert_in(true);
    }

    /// `antwort`: siehe [`ANDERES`]
    fn geaendert_in(&mut self, antwort: bool) {
        self.aenderungen = self.aenderungen.wrapping_add(1);
        if antwort
            && !ANDERES.swap(true, std::sync::atomic::Ordering::Relaxed)
            && let Some(wecken) = WECKEN.get()
        {
            wecken();
        }
    }

    /// Steht nichts an, was die Anzeige noch nicht gezeigt hat?
    pub fn alles_gezeigt(&self) -> bool {
        self.schmutz.is_empty() && !self.rolle_offen() && !self.blatt_offen()
    }

    /// Bereich (Bildschirmkoordinaten) als geändert merken.
    pub fn markiere(&mut self, c: Clip) {
        if c.leer() {
            return;
        }
        crate::glas::merk_geaendert(Some(c));
        let c = schmutz_rand(c).schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        if c.leer() {
            return;
        }
        // auch wenn der Bereich schon ansteht: der Inhalt ist neu
        let daneben = self.beruehrt.is_some_and(|s| {
            let r = self.fenster_huelle(s);
            !r.leer() && r.schnitt(c).leer()
        });
        self.geaendert_in(!daneben);
        if self.schmutz.iter().any(|s| s.schnitt(c) == c) {
            return;
        }
        self.schmutz.push(c);
        // Viele kleine Bereiche zu einem zusammenfassen
        if self.schmutz.len() > 32 {
            let u = self.schmutz.iter().fold(crate::grafik::LEER, |a, &b| a.vereinigung(b));
            self.schmutz.clear();
            self.schmutz.push(u);
        }
    }

    /// Bildschirmrechteck des Fensters in Slot `s` (leer ohne Fenster).
    pub fn fenster_rechteck(&self, s: usize) -> Clip {
        match self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()) {
            Some(f) if !f.minimiert => Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h },
            _ => crate::grafik::LEER,
        }
    }

    /// Bildschirmbereiche eines Fensters, die nicht von höheren Fenstern verdeckt sind.
    pub fn sichtbare_fensterteile(&self, s: usize, bereich: Clip, ausgabe: impl FnMut(Clip)) {
        let Some(position) = self.stapel.iter().position(|&slot| slot == s) else { return };
        let bereich = bereich
            .schnitt(self.fenster_rechteck(s))
            .schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        let verdeckt = self.stapel[position + 1..].iter().map(|&slot| self.fenster_rechteck(slot));
        bereich.sichtbare_teile(verdeckt, ausgabe);
    }

    /// Aktiviert die vollständige Redraw-Koordination, ohne Pixel zu reservieren.
    pub fn direkt_redraw_einschalten(&mut self, jetzt_ns: u64) {
        self.direkt_redraw_aktiv = true;
        for f in self.slots.iter_mut().flatten().filter_map(|fz| fz.fenster.as_mut()) {
            f.buf = bild_aus(Puffer::neu(0, 0, 0));
        }
        let bereich = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.markiere(bereich);
        self.direkt_hintergrund_schaden = vec![bereich];
        self.direkt_redraw_anfordern(bereich, jetzt_ns);
    }

    /// One application drawing allocation, serialized by the world mutex.
    pub fn app_zeichenpuffer_einschalten(&mut self) -> Result<(), DirektZielFehler> {
        if !self.direkt_redraw_aktiv { return Err(DirektZielFehler::NichtAktiv); }
        let w = usize::try_from(self.w).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZielFehler::UngueltigeFlaeche)?;
        if w == 0 || h == 0 { return Err(DirektZielFehler::UngueltigeFlaeche); }
        if let Some(puffer) = self.app_zeichenpuffer.as_ref()
            && (puffer.borrow().bild.w, puffer.borrow().bild.h) == (w, h)
        {
            return Ok(());
        }
        let grenze = crate::grafik::fenster_grenze(
            true, crate::prozess::system_frei(), crate::prozess::system_frei_gesamt(),
        );
        let bild = Puffer::versuche(w, h, 0, grenze).ok_or(DirektZielFehler::KeinSpeicher)?;
        self.app_zeichenpuffer = Some(core::cell::RefCell::new(AppZeichenpuffer { bild, besitzer: None }));
        Ok(())
    }

    fn app_zeichenpuffer_verwerfen(&self) {
        if let Some(puffer) = self.app_zeichenpuffer.as_ref() {
            puffer.borrow_mut().besitzer = None;
        }
    }

    pub fn direkt_arbeit_offen(&self, fenster_gesehen: bool) -> bool {
        self.direkt_redraw_aktiv && (self.direkt_ziel_benoetigt
            || (!self.schmutz.is_empty()
                && (fenster_gesehen || self.slots.iter().flatten().any(|fz| fz.fenster.as_ref().is_some_and(|f| !f.minimiert)))))
    }

    /// Strukturelle Änderung, die im Direktmodus ein Neuzeichnen benötigt.
    pub fn direkt_beschaedigt(&mut self, bereich: Clip) {
        if self.direkt_redraw_aktiv {
            self.app_zeichenpuffer_verwerfen();
            let bereich = bereich.schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
            if bereich.leer() { return; }
            self.markiere(bereich);
            if !self.direkt_hintergrund_schaden.iter().any(|r| r.schnitt(bereich) == bereich) {
                self.direkt_hintergrund_schaden.push(bereich);
                if self.direkt_hintergrund_schaden.len() > 16 {
                    let gesamt = self.direkt_hintergrund_schaden.iter().fold(crate::grafik::LEER, |a, &b| a.vereinigung(b));
                    self.direkt_hintergrund_schaden.clear();
                    self.direkt_hintergrund_schaden.push(gesamt);
                }
            }
            self.direkt_redraw_anfordern(bereich, crate::zeit::nanos());
        }
    }

    /// Repariert ausstehende Hintergrundschäden; bei Fehler bleiben sie erhalten.
    pub fn direkt_hintergrund_erneuern(&mut self, pixel: &mut [u16], flip: bool) -> Result<Clip, DirektZeichenfehler> {
        let mut beruehrt = crate::grafik::LEER;
        for &bereich in &self.direkt_hintergrund_schaden {
            beruehrt = beruehrt.vereinigung(self.direkt_hintergrund_zeichnen(pixel, flip, bereich)?);
        }
        self.direkt_hintergrund_schaden.clear();
        Ok(beruehrt)
    }

    /// Sichtbare Fenster im beschädigten Bereich um vollständiges Neuzeichnen bitten.
    pub fn direkt_redraw_anfordern(&mut self, bereich: Clip, jetzt_ns: u64) {
        if !self.direkt_redraw_aktiv { return; }
        let mut angefordert = false;
        for i in 0..self.stapel.len() {
            let slot = self.stapel[i];
            let mut sichtbar = false;
            self.sichtbare_fensterteile(slot, bereich, |_| sichtbar = true);
            if sichtbar && let Some(fz) = self.slots.get_mut(slot).and_then(Option::as_mut) {
                fz.direkt_redraw.anfordern(jetzt_ns);
                fz.redraw = true;
                angefordert = true;
            }
        }
        if angefordert { wecken(); }
    }

    /// Ob noch gewartet werden muss; enthält TIDs, für die einmal zu warnen ist.
    pub fn direkt_redraw_status(&mut self, jetzt_ns: u64) -> (bool, Vec<u32>) {
        let (warten, warnungen, _) = self.direkt_redraw_status_mit_grenze(jetzt_ns);
        (warten, warnungen)
    }

    fn direkt_redraw_status_mit_grenze(&mut self, jetzt_ns: u64) -> (bool, Vec<u32>, u64) {
        if !self.direkt_redraw_aktiv { return (false, Vec::new(), NEUZEICHNEN_HALTEN_NS); }
        let mut warten = false;
        let mut warnungen = Vec::new();
        let mut grenze = NEUZEICHNEN_HALTEN_NS;
        for i in 0..self.stapel.len() {
            let slot = self.stapel[i];
            let mut sichtbar = false;
            self.sichtbare_fensterteile(slot, self.fenster_rechteck(slot), |_| sichtbar = true);
            if !sichtbar { continue; }
            if let Some(fz) = self.slots.get_mut(slot).and_then(Option::as_mut) {
                match fz.direkt_redraw.stand(jetzt_ns) {
                    DirektRedrawStand::Warten => {
                        warten = true;
                        grenze = grenze.max(fz.direkt_redraw.grenze_ns());
                    }
                    DirektRedrawStand::Abgelaufen { warnen: true } => warnungen.push(fz.tid),
                    _ => {}
                }
            }
        }
        (warten, warnungen, grenze)
    }

    fn direkt_flaeche<'a>(&self, pixel: &'a mut [u16], flip: bool) -> Result<Zeichner<'a>, DirektZeichenfehler> {
        let w = usize::try_from(self.w).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        Zeichner::neu_gedreht(pixel, w, h, flip).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)
    }

    /// Hintergrund nur dort erneuern, wo kein Fenster darüber liegt.
    pub fn direkt_hintergrund_zeichnen(
        &self, pixel: &mut [u16], flip: bool, bereich: Clip,
    ) -> Result<Clip, DirektZeichenfehler> {
        let mut z = self.direkt_flaeche(pixel, flip)?;
        let bereich = bereich.schnitt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        let verdeckt = self.stapel.iter().map(|&s| self.fenster_rechteck(s));
        bereich.sichtbare_teile(verdeckt, |teil| {
            z.clip = teil;
            z.fuellen565(0, 0, self.w, self.h, zu565(self.hintergrund));
            if let Some(bild) = &self.hintergrund_bild {
                z.puffer(bild, 0, 0);
            }
        });
        Ok(z.beruehrt)
    }

    /// Zeichnet den Zeiger zuletzt und merkt nur dessen überdeckte Pixel.
    pub fn direkt_zeiger_zeichnen(&self, pixel: &mut [u16], flip: bool) -> Result<Option<DirektZeiger>, DirektZeichenfehler> {
        let w = usize::try_from(self.w).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        let h = usize::try_from(self.h).map_err(|_| DirektZeichenfehler::UngueltigeFlaeche)?;
        if w == 0 || h == 0 || w.checked_mul(h) != Some(pixel.len()) {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        if !self.touchpad { return Ok(None); }
        let bild = self.zeigerbild();
        if bild.px.len() != 32 * 32 { return Err(DirektZeichenfehler::UngueltigerZeiger); }
        let (x0, y0) = (self.maus.x - bild.hot.0, self.maus.y - bild.hot.1);
        let mut sicherung = DirektZeiger { x: x0, y: y0, w, h, flip, pixel: [0; 32 * 32] };
        for y in 0..32usize {
            for x in 0..32usize {
                let (px, py) = (x0 + x as i32, y0 + y as i32);
                if px < 0 || py < 0 || px >= self.w || py >= self.h { continue; }
                let (px, py) = (px as usize, py as usize);
                let i = if flip { px * h + h - 1 - py } else { (w - 1 - px) * h + py };
                sicherung.pixel[y * 32 + x] = pixel[i];
                let farbe = bild.px[y * 32 + x];
                if farbe >> 24 >= 128 { pixel[i] = zu565(farbe); }
            }
        }
        Ok(Some(sicherung))
    }

    pub(crate) fn gepuffert_zeichnen(
        &mut self, s: usize, mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<Clip, DirektZeichenfehler> {
        let skin = self.skin.clone();
        let fe = self.slots.get_mut(s).and_then(Option::as_mut).and_then(|fz| fz.fenster.as_mut())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let (ax, ay, aw, ah) = fe.arbeitsbereich(&skin);
        let relativ = fe.flags & 2 != 0;
        let mit_skin = matches!(fe.stil, 3 | 4);
        let mut bild = fe.bild();
        let mut z = Zeichner::neu(&mut bild);
        if relativ {
            z.ox = ax;
            z.oy = ay;
            z.clip = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
        } else if mit_skin {
            z.oy = fe.versatz;
            z.clip = Clip { x0: ax, y0: ay, x1: ax + aw, y1: ay + ah };
        } else {
            z.clip = Clip { x0: 0, y0: 0, x1: fe.w, y1: fe.h };
        }
        zeichnen(&mut z);
        Ok(if fe.minimiert { crate::grafik::LEER } else { z.beruehrt.verschoben(fe.x, fe.y) })
    }

    /// Keep the window backing store current while drawing an unobscured window
    /// to a single panel framebuffer. Covered windows remain compositor-owned.
    pub fn einzelbild_zeichnen(
        &mut self, s: usize, pixel: &mut [u16], flip: bool,
        mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<bool, DirektZeichenfehler> {
        if usize::try_from(self.w).ok().and_then(|w| usize::try_from(self.h).ok().and_then(|h| w.checked_mul(h)))
            != Some(pixel.len())
        {
            return Err(DirektZeichenfehler::UngueltigeFlaeche);
        }
        let rechteck = self.fenster_rechteck(s);
        let bildschirm = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        let direkt = !self.touchpad && !rechteck.leer() && rechteck.schnitt(bildschirm) == rechteck
            && self.stapel.iter().position(|&slot| slot == s).is_some_and(|position|
                self.stapel[position + 1..].iter().all(|&slot| self.fenster_rechteck(slot).schnitt(rechteck).leer()));
        let bereich = self.gepuffert_zeichnen(s, &mut zeichnen)?;
        if direkt {
            match self.direkt_zeichnen(s, pixel, flip, &mut zeichnen) {
                Ok(_) => return Ok(true),
                Err(error) => {
                    self.markiere(bereich);
                    return Err(error);
                }
            }
        }
        self.markiere(bereich);
        Ok(false)
    }

    /// Eine Zeichenoperation auf die sichtbaren Clientbereiche des Fensters anwenden.
    /// Die Operation wird je sichtbarem, disjunktem Rechteck erneut aufgerufen.
    pub fn direkt_zeichnen(
        &self,
        s: usize,
        pixel: &mut [u16],
        flip: bool,
        mut zeichnen: impl FnMut(&mut Zeichner<'_>),
    ) -> Result<Clip, DirektZeichenfehler> {
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let mut z = self.direkt_flaeche(pixel, flip)?;
        let (ax, ay, aw, ah) = f.arbeitsbereich(&self.skin);
        let relativ = f.flags & 2 != 0;
        let mit_skin = matches!(f.stil, 3 | 4);
        let (ox, oy) = if relativ { (ax, ay) } else { (0, if mit_skin { f.versatz } else { 0 }) };
        let clip = if relativ || mit_skin {
            Clip { x0: f.x + ax, y0: f.y + ay, x1: f.x + ax + aw, y1: f.y + ay + ah }
        } else {
            self.fenster_rechteck(s)
        };
        if let Some(puffer) = self.app_zeichenpuffer.as_ref() {
            let mut puffer = puffer.borrow_mut();
            if (puffer.bild.w, puffer.bild.h) != (self.w as usize, self.h as usize) {
                return Err(DirektZeichenfehler::UngueltigeFlaeche);
            }
            let besitzer = (s, z.p.px.as_ptr() as usize, flip);
            if puffer.besitzer != Some(besitzer) {
                let (w, h) = (puffer.bild.w, puffer.bild.h);
                self.sichtbare_fensterteile(s, clip, |teil| {
                    for y in teil.y0 as usize..teil.y1 as usize {
                        for x in teil.x0 as usize..teil.x1 as usize {
                            let i = if flip { x * h + h - 1 - y } else { (w - 1 - x) * h + y };
                            puffer.bild.px[y * w + x] = z.p.px[i];
                        }
                    }
                });
                puffer.besitzer = Some(besitzer);
            }
            let mut beruehrt = crate::grafik::LEER;
            self.sichtbare_fensterteile(s, clip, |teil| {
                let aenderung = {
                    let mut app = Zeichner::neu(&mut puffer.bild);
                    app.bx = f.x;
                    app.by = f.y;
                    app.ox = f.x + ox;
                    app.oy = f.y + oy;
                    app.clip = teil;
                    zeichnen(&mut app);
                    app.beruehrt
                };
                z.clip = teil.schnitt(aenderung);
                z.puffer(&puffer.bild, 0, 0);
                beruehrt = beruehrt.vereinigung(aenderung);
            });
            return Ok(beruehrt);
        }
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x + ox;
        z.oy = f.y + oy;
        self.sichtbare_fensterteile(s, clip, |teil| {
            z.clip = teil;
            zeichnen(&mut z);
        });
        Ok(z.beruehrt)
    }

    /// Fensterhintergrund und Dekoration auf seine sichtbaren Bereiche zeichnen.
    pub fn direkt_fenster_zeichnen(&self, s: usize, pixel: &mut [u16], flip: bool) -> Result<Clip, DirektZeichenfehler> {
        self.app_zeichenpuffer_verwerfen();
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let daten = FensterDekor {
            w: f.w, h: f.h, stil: f.stil, flags: f.flags, arbeit: f.arbeit, kopf: f.kopf,
            titel: &f.titel, arbeitsbereich: f.arbeitsbereich(&self.skin),
        };
        let mut z = self.direkt_flaeche(pixel, flip)?;
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x;
        z.oy = f.y;
        let aktiv = self.aktiv() == Some(s);
        self.sichtbare_fensterteile(s, self.fenster_rechteck(s), |teil| {
            z.clip = teil;
            fenster_auf(&mut z, &daten, &self.skin, aktiv, self.farben[4]);
        });
        Ok(z.beruehrt)
    }

    pub(crate) fn direkt_knopf_zeichnen(
        &self, s: usize, pixel: &mut [u16], flip: bool, rechteck: (i32, i32, i32, i32), farbe: u32,
    ) -> Result<Clip, DirektZeichenfehler> {
        self.app_zeichenpuffer_verwerfen();
        let f = self.slots.get(s).and_then(|fz| fz.as_ref()).and_then(|fz| fz.fenster.as_ref())
            .ok_or(DirektZeichenfehler::KeinFenster)?;
        let mut z = self.direkt_flaeche(pixel, flip)?;
        z.bx = f.x;
        z.by = f.y;
        z.ox = f.x;
        z.oy = f.y;
        let clip = if matches!(f.stil, 3 | 4) {
            let (ax, ay, aw, ah) = f.arbeitsbereich(&self.skin);
            Clip { x0: f.x + ax, y0: f.y + ay, x1: f.x + ax + aw, y1: f.y + ay + ah }
        } else {
            self.fenster_rechteck(s)
        };
        let (x, y, w, h) = rechteck;
        self.sichtbare_fensterteile(s, clip, |teil| {
            z.clip = teil;
            knopf_zeichnen(&mut z, x, y, w, h, farbe);
        });
        Ok(z.beruehrt)
    }

    /// Z81: wie [`Welt::fenster_rechteck`], samt Schatten.
    pub fn fenster_huelle(&self, s: usize) -> Clip {
        let c = self.fenster_rechteck(s);
        let rund = self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.umriss(self.w) != Umriss::default());
        if c.leer() || !rund {
            return c;
        }
        Clip { x0: c.x0 - SCHATTEN, y0: c.y0 - SCHATTEN + SCHATTEN_VERSATZ, x1: c.x1 + SCHATTEN, y1: c.y1 + SCHATTEN + SCHATTEN_VERSATZ }
    }

    /// Q2.2: Fenster, deren Programm gerade neu zeichnet (12.1 ohne 12.2).
    /// Die Fenstergrenze ist standardmäßig [`NEUZEICHNEN_HALTEN_NS`].
    pub fn in_arbeit(&mut self, jetzt_ns: u64) -> Vec<Clip> {
        self.in_arbeit_slots(jetzt_ns).into_iter().map(|s| self.fenster_rechteck(s)).collect()
    }

    /// Wo das Fenster in Slot `s` auf dem Schirm Spuren hat: seine Hülle, und
    /// solange es erscheint und aufsteigt, auch das Stück darunter.
    pub(crate) fn fenster_schmutz(&self, s: usize) -> Clip {
        let r = self.fenster_huelle(s);
        if self.einblenden_laeuft(s) && !r.leer() { Clip { y1: r.y1 + EINBLENDEN_WEG, ..r } } else { r }
    }

    /// Q2.2: Fenster (Slots), deren Programm gerade neu zeichnet (12.1 ohne
    /// 12.2, höchstens [`NEUZEICHNEN_HALTEN_NS`] lang – ein Programm, das
    /// 12.2 vergisst, hält den Schirm so nicht an).
    pub(crate) fn in_arbeit_slots(&mut self, jetzt_ns: u64) -> Vec<usize> {
        /// längere Pause zwischen zwei Bildern: das Halten beginnt neu
        const HALTEN_LUECKE_NS: u64 = 50_000_000;
        let mut aus = Vec::new();
        for s in 0..self.slots.len() {
            let Some(f) = self.slots[s].as_ref() else { continue };
            let grenze = f.direkt_redraw.grenze_ns();
            let zeichnet = f.neuzeichnen_seit.is_some_and(|t| jetzt_ns.saturating_sub(t) < grenze);
            // (ein Fenster, das noch gar nicht zu sehen ist, hält nichts auf:
            // darunter schliesst sich etwa gerade das Startmenü; an seiner
            // Stelle steht vielleicht noch sein altes Bild)
            if !zeichnet || f.abgang_offen.is_some() || self.noch_unsichtbar(s) {
                if let Some(f) = self.slots[s].as_mut() {
                    f.gehalten_seit = None;
                }
                continue;
            }
            let Some(f) = self.slots[s].as_mut() else { continue };
            let seit = match f.gehalten_seit {
                Some((b, zuletzt)) if jetzt_ns.saturating_sub(zuletzt) <= HALTEN_LUECKE_NS => b,
                _ => jetzt_ns,
            };
            f.gehalten_seit = Some((seit, jetzt_ns));
            if jetzt_ns.saturating_sub(seit) >= grenze {
                // lange genug gehalten: dieses Bild zeigt den Stand
                f.gehalten_seit = None;
                continue;
            }
            if !self.fenster_rechteck(s).leer() {
                aus.push(s);
            }
        }
        aus
    }

    /// Die Ausgabe hat nachgesehen: Was fertig ist, kommt auf dieses Bild,
    /// ausser in den Fenstern, die sie noch zurückhält.
    pub(crate) fn fertiges_genommen(&mut self, jetzt_ns: u64, gehalten: &[usize]) {
        self.nachgesehen = jetzt_ns;
        for (s, f) in self.slots.iter_mut().enumerate() {
            if let Some(f) = f.as_mut().filter(|_| !gehalten.contains(&s)) {
                f.ungezeigt = false;
            }
        }
        if core::mem::take(&mut self.wartet_aufs_zeigen) {
            wecken();
        }
    }

    /// Fenster in Slot `s` als geändert merken.
    pub fn markiere_fenster(&mut self, s: usize) {
        if self.noch_unsichtbar(s) {
            // (am Saum der Ecken scheint es unter seinem alten Bild durch)
            if self.altes_bild_davor(s) {
                let (kasten, umriss) = (self.fenster_rechteck(s), self.umriss_von(s));
                self.ecken_markieren(kasten, umriss, 0);
                self.blatt_beruehrt(s);
                self.abgang_auch(s, kasten.verschoben(-kasten.x0, -kasten.y0));
            }
            return;
        }
        let r = self.fenster_schmutz(s);
        self.markiere(r);
    }

    /// Kopf und Rahmen des Fensters in Slot `s` neu zeichnen (aktiv/inaktiv)
    /// und genau das als geändert merken.
    ///
    /// Wartet das Programm auf ein Ereignis, zeichnet es ihn gleich selbst
    /// ([`rahmen_nachziehen`]): Hier stünde so lange die ganze Welt, und mit
    /// ihr die Anzeige (am Guition bis 75 ms beim Fensterwechsel).
    pub(crate) fn rahmen_frisch(&mut self, s: usize) {
        if self.rahmen_abgeben(s) {
            return;
        }
        let davor = self.umriss_gezeichnet(s);
        self.kopf_neu(s);
        self.rahmen_ist_neu(s, davor);
    }

    /// Den Rahmen jemandem überlassen, der ihn zeichnet, ohne die Welt zu
    /// halten (am Waveshare 25 ms): dem Programm, wenn es wartet, sonst der
    /// Taskleiste ([`rahmen_ausstehende`]). false: Sein Bild liegt gepackt,
    /// oder es gibt keine.
    fn rahmen_abgeben(&mut self, s: usize) -> bool {
        let Some(fz) = self.slots.get_mut(s).and_then(|f| f.as_mut()) else { return false };
        let Some(f) = fz.fenster.as_mut().filter(|f| matches!(f.stil, 3 | 4) && !f.abgelegt()) else { return false };
        if !fz.wartet {
            let stelle = self.rahmen_liste.iter_mut().find(|p| p.is_none_or(|p| p == s)).filter(|_| self.listen_beobachter.is_some());
            let Some(p) = stelle else { return false };
            *p = Some(s);
        }
        f.ungefaehr = false;
        f.rahmen_offen = true;
        WECKER.notify_all();
        true
    }

    /// Soll das Programm in Slot `s` seinen Rahmen jetzt zeichnen?
    pub(crate) fn rahmen_faellig(&self, s: usize) -> bool {
        self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.rahmen_offen && !f.abgelegt())
    }

    /// Umriss, für den der Rahmen zuletzt gezeichnet wurde.
    fn umriss_gezeichnet(&self, s: usize) -> Option<Umriss> {
        self.slots.get(s)?.as_ref()?.fenster.as_ref().map(|f| f.umriss_rahmen)
    }

    /// Der Rahmen steht neu im Bild des Fensters; `davor` = sein Umriss bisher.
    fn rahmen_ist_neu(&mut self, s: usize, davor: Option<Umriss>) {
        if davor != self.umriss_gezeichnet(s) || self.einblenden_versetzt(s) {
            return self.markiere_fenster(s);
        }
        if !self.noch_unsichtbar(s) {
            self.rahmen_markieren(s, 4);
            // (sein Schatten wird kräftiger oder schwächer)
            let spur = self.spur(s);
            self.spur_markieren(spur, true);
        }
    }

    /// Die ersten `n` Teile des Rahmens ([`rahmen_teile`]) sind neu.
    pub(crate) fn rahmen_markieren(&mut self, s: usize, n: usize) {
        let unsichtbar = self.noch_unsichtbar(s);
        if !unsichtbar && self.einblenden_versetzt(s) {
            return self.markiere_fenster(s);
        }
        let hoehe = self.skin.hoehe;
        let Some(f) = self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).filter(|f| !f.minimiert && matches!(f.stil, 3 | 4)) else { return };
        let (fx, fy, teile) = (f.x, f.y, rahmen_teile(f.w, f.h, hoehe.min(f.h)));
        for (x, y, w, h) in teile.into_iter().take(n) {
            let teil = Clip { x0: x, y0: y, x1: x + w, y1: y + h };
            if unsichtbar {
                self.abgang_auch(s, teil);
            } else {
                self.markiere(teil.verschoben(fx, fy));
            }
        }
    }

    /// Was das Fenster in Slot `s` auf dem Schirm hinterlässt, bevor es geht.
    pub(crate) fn spur(&self, s: usize) -> Spur {
        let nie = self.einblenden_wartet(s);
        Spur { huelle: if nie { crate::grafik::LEER } else { self.fenster_schmutz(s) }, kasten: self.fenster_rechteck(s), umriss: self.umriss_von(s) }
    }

    /// Es ist weg. `steht` = sein altes Bild steht noch genauso da
    /// ([`Welt::abgang_schliessen`]): Dann fehlt nur sein Schatten.
    pub(crate) fn spur_markieren(&mut self, Spur { huelle: h, kasten: k, umriss: u }: Spur, steht: bool) {
        if !steht {
            return self.markiere(h);
        }
        // (minimiert: Da ist nichts, und mit seiner Lage lässt sich nicht rechnen)
        if u == Umriss::default() || k.leer() {
            return;
        }
        // ringsum, und in den Ecken, wo er durchscheint
        let l = u.luft + 1;
        let (oben, unten) = (k.y0 + l, k.y1 - l);
        self.markiere(Clip { y1: oben, ..h });
        self.markiere(Clip { y0: unten, ..h });
        self.markiere(Clip { x1: k.x0 + l, y0: oben, y1: unten, ..h });
        self.markiere(Clip { x0: k.x1 - l, y0: oben, y1: unten, ..h });
        self.ecken_markieren(k, u, l);
    }

    fn umriss_von(&self, s: usize) -> Umriss {
        self.slots.get(s).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).map_or(Umriss::default(), |f| f.umriss(self.w))
    }

    /// Die Rundungen des Umrisses `u` am Kasten `k` sind neu, ohne die
    /// ersten `ab` Zeilen am Rand.
    fn ecken_markieren(&mut self, k: Clip, u: Umriss, ab: i32) {
        if u == Umriss::default() || k.leer() {
            return;
        }
        let e = u.luft + u.ecken.max() + 1;
        for (y0, y1) in [(k.y0 + ab, k.y0 + e), (k.y1 - e, k.y1 - ab)] {
            self.markiere(Clip { x0: k.x0, y0, x1: k.x0 + e, y1 });
            self.markiere(Clip { x0: k.x1 - e, y0, x1: k.x1, y1 });
        }
    }

    /// Geänderte Bereiche abholen (und vergessen).
    pub fn schmutz_holen(&mut self) -> Vec<Clip> {
        let mut s = std::mem::take(&mut self.schmutz);
        s.extend(self.rolle_gerollt_ganz());
        s.extend(self.blatt_gewandert_ganz());
        s
    }

    pub fn slot_von(&self, tid: u32) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|f| f.tid == tid))
    }

    pub fn faden(&mut self, tid: u32) -> Option<&mut FadenZ> {
        let s = self.slot_von(tid)?;
        self.slots[s].as_mut()
    }

    /// Titelschrift des Skins (im dunklen Design umgerechnet).
    pub fn titel_farbe(&self) -> u32 {
        if crate::dunkel::AN.load(std::sync::atomic::Ordering::Relaxed) { crate::dunkel::farbe(self.farben[4]) } else { self.farben[4] }
    }

    /// Slot des aktiven Fensters: ein Fenster der Ebene 2 (Sperrbildschirm,
    /// Z51) hat immer Vorrang; sonst das oberste normale (Ebene 0), nicht
    /// minimierte Fenster; gibt es keines, das oberste überhaupt.
    pub fn aktiv(&self) -> Option<usize> {
        let sichtbar = |s: usize, nur_normal: bool| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| !f.minimiert && (!nur_normal || f.ebene == 0))
        };
        let sperre = |s: usize| self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| !f.minimiert && f.ebene >= 2);
        self.stapel
            .iter()
            .rev()
            .copied()
            .find(|&s| sperre(s))
            .or_else(|| self.stapel.iter().rev().copied().find(|&s| sichtbar(s, true)))
            .or_else(|| self.stapel.iter().rev().copied().find(|&s| sichtbar(s, false)))
    }

    /// Hat ein Textfeld den Fokus, das der Nutzer vor sich hat? Kommt ein
    /// anderes gewöhnliches Fenster nach vorn, ruht es (die Tastatur geht weg
    /// und das Fenster senkt sich), bis seines zurückkehrt.
    pub(crate) fn textfeld_vorn(&self) -> bool {
        let Some(tid) = self.textfokus else { return false };
        let Some(s) = self.slot_von(tid) else { return true };
        let gewoehnlich = |s: usize| self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| !f.minimiert && f.ebene == 0);
        self.ebene_von(s) != 0 || self.stapel.iter().rev().copied().find(|&s| gewoehnlich(s)) == Some(s)
    }

    pub(crate) fn ebene_von(&self, s: usize) -> i32 {
        self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).map_or(0, |f| f.ebene)
    }

    /// Fenster in Slot `s` an die richtige Stelle seiner Ebene (oben in ihr).
    pub(crate) fn einreihen(&mut self, s: usize) {
        self.stapel.retain(|&x| x != s);
        let e = self.ebene_von(s);
        // Die Taskleiste liegt in ihrer Ebene immer unten: ein Tipp auf sie
        // verdeckte sonst die Glas-Insel (Z85). Im alten Stil wie bisher
        let unten = !crate::thema::oldschool() && self.slots[s].as_ref().is_some_and(|f| f.name == "@taskbar");
        let davor = |x: i32| if unten { x >= e } else { x > e };
        let pos = self.stapel.iter().position(|&x| davor(self.ebene_von(x))).unwrap_or(self.stapel.len());
        self.stapel.insert(pos, s);
    }

    /// Funktion 18.25.2: Ebene setzen; ohne Fenster für das nächste. (Entstünde
    /// ein Menü als gewöhnliches Fenster, verlöre das vordere Fenster kurz den
    /// Fokus: Sein Rahmen und das Menü selbst würden zweimal gezeichnet.)
    pub fn ebene_setzen(&mut self, s: usize, ebene: i32) -> bool {
        let alt_aktiv = self.aktiv();
        let alt_position = self.stapel.iter().position(|&slot| slot == s);
        let Some(fz) = self.slots.get_mut(s).and_then(|f| f.as_mut()) else { return false };
        let Some(f) = fz.fenster.as_mut() else {
            fz.ebene_vorab = ebene.clamp(-2, 2);
            return true;
        };
        // −2 Desktop, 0 normal, 1 oben (Taskleiste, Tastatur), 2 Sperre
        let alt = f.ebene;
        let alt_ebene = alt;
        f.ebene = ebene.clamp(-2, 2);
        lage_neu();
        f.immer_oben = f.ebene >= 1;
        // Review Z53: dunkles Design gilt nur auf Ebene 0 – wer die Ebene
        // nach dem ersten Zeichnen wechselt (Taskleiste, Sperre), zeichnet
        // neu, sonst bliebe das erste Bild falsch umgefärbt
        if (alt == 0) != (f.ebene == 0) {
            if let Some(fz) = self.slots[s].as_mut() {
                fz.redraw = true;
            }
        }
        self.einreihen(s);
        self.markiere_fenster(s);
        let neu_aktiv = self.aktiv();
        if alt_aktiv != neu_aktiv {
            for a in [alt_aktiv, neu_aktiv].into_iter().flatten() {
                self.rahmen_frisch(a);
            }
        }
        if alt_ebene != self.ebene_von(s) || alt_position != self.stapel.iter().position(|&slot| slot == s) {
            self.direkt_beschaedigt(self.fenster_rechteck(s));
        }
        true
    }

    pub fn faden_neu(&mut self, tid: u32, pid: u32, name: &str) {
        let z = FadenZ {
            tid,
            pid,
            name: name.into(),
            maske: 7,
            redraw: true,
            tasten: VecDeque::new(),
            tasten_uebersehen: 0,
            gedrueckte_knoepfe: VecDeque::new(),
            neuzeichnen_seit: None,
            direkt_redraw: DirektRedraw::default(),
            zurueck: 0,
            innenrand: (0, 0, 0, 0),
            rueckfrage: false,
            ebene_vorab: 0,
            verborgen_vorab: false,
            entbehrlich: false,
            klappe: false,
            zu_ab: None,
            finger_selbst: false,
            finger: VecDeque::new(),
            finger_offen: false,
            geboren: MESSEN.load(core::sync::atomic::Ordering::Relaxed).then(crate::zeit::nanos),
            teilweise: false,
            innen: false,
            bild_gesehen: 0,
            gehalten_seit: None,
            ungezeigt: false,
            rollt: (false, false),
            schwung: false,
            rad_umsonst: 0,
            knopf_um: None,
            uebergang: 0,
            abgang_offen: None,
            grund_seit: None,
            tipp_offen: None,
            voraus: None,
            stuecke: Default::default(),
            blatt: None,
            blaettern: 0,
            blatt_gesucht: None,
            inhalt: None,
            vorrat_umsonst: 0,
            startet: false,
            maus_ev: false,
            maus_ereignisse: 0,
            maus_neu: 0,
            druck_lagen: [None; 4],
            druck_gemeldet: 0,
            hat_druck: false,
            hg_ev: false,
            ipc_ev: false,
            netz_ev: false,
            tasten_modus: 0,
            scroll: (0, 0),
            scroll_px: (0, 0),
            scroll_x: 0,
            px_rollen: false,
            sichten: Vec::new(),
            ecken: Default::default(),
            lage_offen: None,
            still_ab: 0,
            bereit_ab: 0,
            bereit_umsonst: 0,
            schau: None,
            wisch_nr: 0,
            zoom: (1000, 0, 0),
            wartet: false,
            hell: false,
            fenster: None,
        };
        match self.slots.iter().skip(2).position(Option::is_none) {
            Some(i) => self.slots[i + 2] = Some(z),
            None => self.slots.push(Some(z)),
        }
    }

    pub fn faden_weg(&mut self, tid: u32) {
        crate::glas::faden_weg(tid);
        crate::vorrat::faden_weg(tid);
        self.fokus_weg(tid);
        if let Some(einzelbild) = self.einzelbild.as_mut()
            && einzelbild.besitzer == Some(tid)
        {
            einzelbild.besitzer = None;
        }
        if let Some(s) = self.slot_von(tid) {
            let alt_aktiv = self.aktiv();
            let alt = self.fenster_rechteck(s);
            self.markiere_fenster(s);
            self.rolle_abbrechen(s);
            self.leuchten_ende(s);
            let spur = self.spur(s);
            let faden = self.slots[s].take();
            let hatte_fenster = faden.as_ref().is_some_and(|f| f.fenster.is_some());
            let steht = faden.and_then(|f| f.fenster.map(|w| (f.name, w))).is_some_and(|(name, f)| self.abgang_schliessen(s, &name, f));
            self.spur_markieren(spur, steht);
            if self.listen_beobachter == Some(tid) {
                self.listen_beobachter = None;
            }
            self.nach_fenster_weg(s, hatte_fenster, alt_aktiv);
            self.direkt_beschaedigt(alt);
        }
    }

    /// Fenster des Fadens `tid` sofort vom Schirm (und aus der Taskleiste)
    /// nehmen; der Faden läuft weiter (ESP32-OS-Erweiterung). Extremtest
    /// 7.12.: der Browser speicherte nach dem Schliessen noch bis zu 4,7 s
    /// Verlauf und Cookies – so lange stand sein Fenster und fing die
    /// nächsten Tipps ab, die dem Fenster dahinter galten.
    pub fn fenster_entfernen(&mut self, tid: u32) {
        let Some(s) = self.slot_von(tid) else { return };
        if !self.slots[s].as_ref().is_some_and(|f| f.fenster.is_some()) {
            return;
        }
        self.fokus_weg(tid);
        let alt_aktiv = self.aktiv();
        let alt = self.fenster_rechteck(s);
        self.markiere_fenster(s);
        self.rolle_abbrechen(s);
        self.leuchten_ende(s);
        let spur = self.spur(s);
        let steht = self.slots[s].as_mut().and_then(|f| Some((f.name.clone(), f.fenster.take()?))).is_some_and(|(name, f)| self.abgang_schliessen(s, &name, f));
        self.spur_markieren(spur, steht);
        let beobachter = self.listen_beobachter == Some(tid);
        self.nach_fenster_weg(s, !beobachter, alt_aktiv);
        self.direkt_beschaedigt(alt);
    }

    /// Das Fenster in Slot `s` geht in die Taskleiste; `kopie` = sein Bild,
    /// wenn es jemand schon kopiert hat.
    pub(crate) fn minimieren(&mut self, s: usize, kopie: Option<Puffer>) {
        self.rolle_abbrechen(s);
        self.leuchten_ende(s);
        let spur = self.spur(s);
        let steht = self.abgang_minimieren(s, kopie);
        if self.aktiv() == Some(s) {
            self.tastatur_ruht();
        }
        if let Some(f) = self.slots[s].as_mut() {
            // Das Programm bleibt trotz Kreuz in der Leiste (laufender Timer)
            f.zu_ab = None;
            if let Some(f) = f.fenster.as_mut() {
                f.minimiert = true;
            }
        }
        self.spur_markieren(spur, steht);
    }

    /// Zeiger (Touchpad) und Textfokus eines Fadens freigeben.
    fn fokus_weg(&mut self, tid: u32) {
        if self.touchpad && self.zeiger.iter().flatten().any(|(t, _)| *t == tid) {
            let r = self.zeiger_rechteck();
            self.markiere(r);
        }
        for z in self.zeiger.iter_mut() {
            if z.as_ref().is_some_and(|(t, _)| *t == tid) {
                *z = None;
            }
        }
        if self.textfokus == Some(tid) {
            self.textfokus = None;
            self.textfeld = None;
            self.tastatur_manuell = None;
        }
    }

    /// Nach dem Entfernen des Fensters in Slot `s`: Karten der App-Übersicht
    /// (sonst stünden sie über dem nächsten Fenster in diesem Slot), Stapel,
    /// Taskleiste, gehaltener Druck, neues aktives Fenster.
    fn nach_fenster_weg(&mut self, s: usize, liste_melden: bool, alt_aktiv: Option<usize>) {
        if let Some(faden) = self.slots.get_mut(s).and_then(Option::as_mut) {
            faden.direkt_redraw.grenze_setzen(0);
        }
        let tid = self.slots.get(s).and_then(Option::as_ref).map(|f| f.tid);
        if let Some(einzelbild) = self.einzelbild.as_mut()
            && tid.is_some() && einzelbild.besitzer == tid
        {
            einzelbild.besitzer = None;
        }
        self.karten_ohne(s);
        self.stapel.retain(|&x| x != s);
        if liste_melden {
            self.liste_geaendert();
        }
        if self.druck.is_some_and(|d| d.0 == s) {
            self.druck = None;
        }
        if alt_aktiv == Some(s)
            && let Some(n) = self.aktiv()
        {
            self.kopf_neu(n);
            self.markiere_fenster(n);
            self.direkt_beschaedigt(self.fenster_rechteck(n));
        }
        if alt_aktiv == Some(s) {
            self.tastatur_ruht();
            if let Some(n) = self.aktiv() {
                self.rahmen_frisch(n);
            }
        }
    }

    /// Eine von Hand geöffnete Tastatur galt dem Fenster davor.
    fn tastatur_ruht(&mut self) {
        if self.tastatur_manuell == Some(true) && !crate::thema::oldschool() {
            self.tastatur_manuell = None;
        }
    }

    /// Fenster nach oben holen (innerhalb seiner Ebene) und – bei Ebene 0 –
    /// aktivieren. Minimierte Fenster werden wiederhergestellt.
    pub fn aktivieren(&mut self, s: usize) {
        self.aktivieren_mit(s, true);
    }

    /// `zeichnen` = Rahmen und Kopf von `s` neu zeichnen; nicht nötig bei
    /// einem neuen Fenster, das gleich ganz gezeichnet wird.
    /// Ohne `zeichnen` bleibt auch der Rahmen des bisher aktiven Fensters offen
    /// (sein Slot): [`rahmen_nachziehen`], wenn die Welt wieder frei ist.
    pub fn aktivieren_mit(&mut self, s: usize, zeichnen: bool) -> Option<usize> {
        let alt = self.aktiv();
        let vorher = self.stapel.iter().position(|&x| x == s);
        // Wiederhergestellt (war minimiert): immer neu zusammensetzen – auch
        // wenn es schon oben lag und das aktive Fenster gleich bleibt
        // (Fenster der Ebene ≥ 1 wie die Bildschirmtastatur werden nie aktiv).
        let mut war_minimiert = false;
        if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && f.minimiert
        {
            f.minimiert = false;
            war_minimiert = true;
        }
        self.einreihen(s);
        // Lag es schon, wo es hingehört? (Nicht „ganz oben“: dort liegt immer
        // die Taskleiste – jeder Tipp zeichnete sonst Titel und Leiste neu.)
        let war_oben = vorher.is_some() && self.stapel.iter().position(|&x| x == s) == vorher;
        let neu = self.aktiv();
        if alt != neu || war_minimiert || !war_oben {
            self.liste_geaendert();
        }
        if alt != neu {
            if let Some(a) = alt {
                self.kopf_neu(a);
                self.markiere_fenster(a);
                self.direkt_beschaedigt(self.fenster_rechteck(a));
            }
            self.tastatur_ruht();
        }
        let mut offen = None;
        if alt != neu
            && let Some(a) = alt
        {
            if zeichnen {
                self.rahmen_frisch(a);
            } else if let Some(f) = self.slots[a].as_mut().and_then(|f| f.fenster.as_mut()).filter(|f| matches!(f.stil, 3 | 4)) {
                f.rahmen_offen = true;
                offen = alt;
            }
        }
        if war_minimiert {
            self.einblenden_beginnen(s, crate::zeit::nanos());
        }
        if !war_oben || war_minimiert || !zeichnen {
            if zeichnen && !self.rahmen_abgeben(s) {
                self.kopf_neu(s);
            }
            self.markiere_fenster(s);
            self.direkt_beschaedigt(self.fenster_rechteck(s));
        } else if alt != neu {
            self.rahmen_frisch(s);
        }
        offen
    }

    /// Z116: Offene Rückfrage des Programms, dem das Fenster in Slot `s`
    /// gehört (None: keine, oder `s` ist selbst eine; Stil „KolibriOS“ wie dort).
    /// Ein Menü über der Frage gehört zu ihr: „Einfügen“ in ihrem Textfeld.
    pub(crate) fn frage_vor(&self, s: usize) -> Option<usize> {
        let f = self.slots.get(s)?.as_ref().filter(|f| !f.rueckfrage && !crate::thema::oldschool())?;
        let i = self.stapel.iter().rposition(|&i| i != s && self.slots.get(i).and_then(|g| g.as_ref()).is_some_and(|g| g.pid == f.pid && g.rueckfrage && g.fenster.is_some()))?;
        (!f.klappe || !self.stapel[i..].contains(&s)).then_some(self.stapel[i])
    }

    /// Z153: Wartet irgendein Programm auf die Antwort einer Rückfrage?
    pub fn frage_offen(&self) -> bool {
        self.slots.iter().flatten().any(|f| f.rueckfrage && f.fenster.is_some())
    }

    /// Z125: Das oberste offene Menü: seine Stelle im Stapel.
    fn klappe_oben(&self) -> Option<usize> {
        self.stapel.iter().rposition(|&s| {
            self.slots.get(s).and_then(|f| f.as_ref()).is_some_and(|f| f.klappe && f.fenster.as_ref().is_some_and(|f| !f.minimiert))
        })
    }

    /// Z81: Das Fenster in Slot `s` erscheint (neu oder aus der Taskleiste
    /// zurück). Dienste, die immer da sind (Schreibtisch, Taskleiste,
    /// Tastatur, Sperre), blenden nicht.
    pub fn einblenden_beginnen(&mut self, s: usize, jetzt: u64) {
        self.einblenden_ende();
        if !BEWEGUNG.load(core::sync::atomic::Ordering::Relaxed) || crate::thema::oldschool() {
            return;
        }
        let Some(fz) = self.slots.get(s).and_then(|f| f.as_ref()) else { return };
        let Some(f) = fz.fenster.as_ref() else { return };
        if !matches!(f.stil, 3 | 4) && !matches!(fz.name.as_str(), "@menu" | "@schnell" | "@ordner" | "@notify" | "@suche" | "@insel") {
            return;
        }
        // (zu sehen ist erst etwas, wenn es beginnt: `einblenden_takt`)
        self.einblenden = Some(Einblenden { slot: s, angelegt: jetzt, seit: None, deckung: Deckung::Gleich(0), stufen: 0, dauer: EINBLENDEN_NS });
    }

    /// Erscheint das Fenster in Slot `s` gerade?
    pub(crate) fn einblenden_laeuft(&self, s: usize) -> bool {
        self.einblenden.is_some_and(|e| e.slot == s)
    }

    /// Steht es dabei noch nicht an seinem Platz? Ein grosses, über das eine
    /// Kante läuft, tut das von Anfang an.
    fn einblenden_versetzt(&self, s: usize) -> bool {
        self.einblenden.is_some_and(|e| e.slot == s && matches!(e.deckung, Deckung::Gleich(_)))
    }

    /// Soll es gleich erscheinen, ist aber noch nirgends zu sehen?
    pub(crate) fn einblenden_wartet(&self, s: usize) -> bool {
        self.einblenden.is_some_and(|e| e.slot == s && e.seit.is_none())
    }

    /// Wo das Fenster in Slot `s` noch steht, während es erscheint und dabei
    /// aufsteigt: ein Stück unter seinem Rechteck.
    pub(crate) fn einblenden_unten(&self, s: usize) -> Clip {
        if self.einblenden_laeuft(s) { self.fenster_rechteck(s).verschoben(0, EINBLENDEN_WEG) } else { Clip { x0: 0, y0: 0, x1: 0, y1: 0 } }
    }

    /// Wartet das Fenster in Slot `s` noch darauf, zu erscheinen, oder steht
    /// sein altes Bild noch ganz davor?
    pub(crate) fn noch_unsichtbar(&self, s: usize) -> bool {
        self.einblenden_wartet(s) || self.altes_bild_davor(s)
    }

    fn einblenden_ende(&mut self) {
        if let Some(e) = self.einblenden.take() {
            self.einblenden_markieren(e, |r| e.deckung.rest(r));
        }
    }

    /// Der Teil des erscheinenden Fensters, der neu zu zeichnen ist.
    fn einblenden_markieren(&mut self, e: Einblenden, teil: impl Fn(Clip) -> Clip) {
        if self.slots.get(e.slot).and_then(|f| f.as_ref()).is_some_and(|f| f.fenster.is_some()) {
            let mut r = self.fenster_huelle(e.slot);
            if matches!(e.deckung, Deckung::Gleich(_)) {
                r.y1 += EINBLENDEN_WEG;
            }
            self.markiere(teil(r));
        }
    }

    /// Z81: Einblenden weiterführen (vor jedem Bild).
    pub fn einblenden_takt(&mut self, jetzt: u64) {
        let Some(mut e) = self.einblenden else { return };
        let Some(fz) = self.slots.get(e.slot).and_then(|f| f.as_ref()).filter(|f| f.fenster.is_some()) else {
            self.einblenden = None;
            return;
        };
        if e.seit.is_none() && fz.neuzeichnen_seit.is_some() && jetzt.saturating_sub(e.angelegt) < EINBLENDEN_WARTEN_NS {
            if self.leeres_bild(e.slot).is_none_or(|l| jetzt < l.1) {
                return;
            }
            // Der Inhalt braucht noch: Das leere Fenster geht voraus
            e.dauer = EINBLENDEN_LEER_NS;
            crate::startbild::GEZEIGT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        let huelle = self.fenster_huelle(e.slot);
        let gross = Deckung::gross(huelle);
        // (die erste Stufe einer laufenden Kante zeigt sonst noch nichts)
        let mut seit = e.seit.unwrap_or_else(|| Uhr::neu(jetzt, if gross { crate::blende::VORSPRUNG_NS } else { 0 }));
        let t = seit.weiter(jetzt);
        let dauer = Deckung::dauer(huelle, e.dauer);
        if t >= dauer {
            EINBLENDEN_MESSUNG.store(e.stufen << 16 | seit.dauer(), core::sync::atomic::Ordering::Relaxed);
            return self.einblenden_ende();
        }
        let deckung = if gross {
            Deckung::kante(huelle, Richtung::Runter, t, dauer, false)
        } else {
            // schnell anfangen, sanft ankommen
            let rest = ((dauer - t) * 1000 / dauer) as i32;
            Deckung::Gleich(crate::abgang::stufe((32 - 24 * rest / 1000 * rest / 1000).clamp(8, 31), huelle))
        };
        if e.seit.is_none() || deckung != e.deckung {
            let neu = Einblenden { seit: Some(seit), deckung, stufen: e.stufen + 1, ..e };
            self.einblenden = Some(neu);
            self.einblenden_markieren(neu, |r| deckung.geaendert(e.deckung, r));
        } else {
            self.einblenden = Some(Einblenden { seit: Some(seit), ..e });
        }
    }

    /// Allen Programmen mit Fenster ein Neuzeichnen-Ereignis schicken (z. B.
    /// nach dem Wechsel der Sprache oder des Hintergrunds).
    pub fn alle_neu_zeichnen(&mut self) {
        for fz in self.slots.iter_mut().flatten() {
            if fz.fenster.is_some() {
                fz.redraw = true;
            }
        }
        self.direkt_beschaedigt(Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
        wecken();
    }

    /// Kopf (Titelleiste) eines Fensters neu zeichnen (aktiv/inaktiv).
    pub fn kopf_neu(&mut self, s: usize) {
        self.rahmen_neu(s);
    }

    /// Nur den Kopf neu zeichnen (neuer Titel).
    pub fn titel_neu(&mut self, s: usize) {
        let aktiv = self.aktiv() == Some(s);
        let skin = self.skin.clone();
        let titel_farbe = self.titel_farbe();
        if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && matches!(f.stil, 3 | 4)
        {
            f.nachmalen_vormerken();
            let frei = if let Some(mut p) = f.bild_frei().filter(|_| !f.abgelegt()) {
                kopf_zeichnen(f, &mut p, &skin, aktiv, titel_farbe);
                true
            } else {
                false
            };
            f.rahmen_offen |= !frei;
        }
    }

    /// Rahmen und Kopf eines Skin-Fensters neu zeichnen (Programminhalt bleibt).
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn rahmen_neu(&mut self, s: usize) {
        let aktiv = self.aktiv() == Some(s);
        let skin = self.skin.clone();
        let titel_farbe = self.titel_farbe();
        let w = self.w;
        if let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut())
            && matches!(f.stil, 3 | 4)
        {
            f.umriss_rahmen = f.umriss(w);
            // (abgelegt: Aktiv zeichnet sein Programm gleich alles neu)
            if aktiv {
                f.nachmalen_vormerken();
            }
            f.ungefaehr = false;
            // (zeichnet sein Programm gerade, holt es den Rahmen gleich nach)
            let frei = if let Some(mut p) = f.bild_frei().filter(|_| !f.abgelegt()) {
                rahmen_zeichnen(f, &mut p, &skin, aktiv);
                kopf_zeichnen(f, &mut p, &skin, aktiv, titel_farbe);
                true
            } else {
                false
            };
            f.rahmen_offen |= !frei;
        }
        self.ecken_neu(s);
    }

    /// Das Programm in Slot `s` hat fertig gezeichnet: Rahmen nachholen, der
    /// inzwischen neu sollte. true: Es ist der eigene Faden, und er zeichnet
    /// ihn, sobald die Welt frei ist ([`rahmen_nachziehen`]; spätestens, wenn
    /// er wieder auf ein Ereignis wartet).
    pub(crate) fn rahmen_nachholen(&mut self, s: usize) -> bool {
        let faellig = self.rahmen_faellig(s);
        let Some(fz) = self.slots[s].as_mut() else { return false };
        if faellig && crate::prozess::eigene_tid() == Some(fz.tid) {
            return true;
        }
        if fz.fenster.as_mut().is_some_and(|f| core::mem::take(&mut f.rahmen_offen)) {
            self.rahmen_frisch(s);
        }
        false
    }

    /// Oberstes Fenster unter (x, y).
    pub fn fenster_bei(&self, x: i32, y: i32) -> Option<usize> {
        self.stapel.iter().rev().copied().find(|&s| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.enthaelt(x, y))
        })
    }

    /// Kommt auf die Berührung nichts mehr? Das Programm unter dem Finger
    /// wartet wieder auf ein Ereignis, hat keines vor sich, und nichts steht zu
    /// zeichnen an. (Was es danach zeichnet, ist nicht die Antwort darauf.)
    pub fn ohne_antwort(&self) -> bool {
        self.alles_gezeigt() && self.beruehrt.and_then(|s| self.slots[s].as_ref()).is_some_and(|f| f.wartet && !f.wartet_etwas())
    }

    /// Ein Finger setzt auf.
    pub fn aufgesetzt(&mut self, x: i32, y: i32) {
        self.beruehrt = self.fenster_bei(x, y);
    }

    /// Hintergrundbild (Funktion 15) auf Bildschirmgrösse bringen (15.3/15.9).
    pub fn hintergrund_rendern(&mut self) {
        let (bw, bh) = self.hg_groesse;
        if bw == 0 || bh == 0 || self.hg_daten.len() < (bw * bh * 3) as usize {
            self.hintergrund_bild = None;
        } else {
            let (w, h) = (self.w as usize, self.h as usize);
            // (Fotos kommen in voller Auflösung an: jeder Gerätepunkt holt sich
            // seinen eigenen Bildpunkt)
            // (ohne Platz bleibt das alte)
            let Some(mut p) = Puffer::versuche(w, h, 0, crate::prozess::system_frei()) else {
                return crate::sys::debug_text("Hintergrund: zu wenig Systemspeicher");
            };
            let (w, h) = (p.gw(), p.gh());
            for y in 0..h {
                for x in 0..w {
                    let (sx, sy) = if self.hg_modus == 1 {
                        let m = p.mass;
                        (m.logisch(x as i32) as u32 % bw, m.logisch(y as i32) as u32 % bh)
                    } else {
                        ((x as u64 * u64::from(bw) / w as u64) as u32, (y as u64 * u64::from(bh) / h as u64) as u32)
                    };
                    let o = ((sy * bw + sx) * 3) as usize;
                    let c = u32::from(self.hg_daten[o + 2]) << 16 | u32::from(self.hg_daten[o + 1]) << 8 | u32::from(self.hg_daten[o]);
                    p.px[y * w + x] = zu565(c);
                }
            }
            self.hintergrund_bild = Some(p);
        }
        self.hg_zuletzt = Clip { x0: 0, y0: 0, x1: self.w, y1: self.h };
        self.alles();
        for fz in self.slots.iter_mut().flatten() {
            fz.hg_ev = true;
        }
        wecken();
    }

    /// Fensterliste für die Taskleiste (ESP32-OS-Erweiterung).
    pub fn fenster_liste(&self) -> Vec<FensterInfo> {
        let aktiv = self.aktiv();
        self.stapel
            .iter()
            .filter_map(|&s| {
                let fz = self.slots[s].as_ref()?;
                let f = fz.fenster.as_ref()?;
                Some(FensterInfo {
                    slot: s,
                    pid: fz.pid,
                    tid: fz.tid,
                    titel: if f.titel.is_empty() { fz.name.clone() } else { f.titel.clone() },
                    aktiv: aktiv == Some(s),
                    minimiert: f.minimiert,
                    ebene: f.ebene,
                })
            })
            .collect()
    }

    /// Zeigerbild an der aktuellen Mausposition (Fenster darunter bestimmt).
    fn zeigerbild(&self) -> &crate::zeiger::Zeigerbild {
        let h = self
            .fenster_bei(self.maus.x, self.maus.y)
            .and_then(|s| self.slots[s].as_ref()?.fenster.as_ref())
            .map_or(0, |f| f.zeiger);
        match h.checked_sub(1).and_then(|i| self.zeiger.get(i as usize)).and_then(|z| z.as_ref()) {
            Some((_, b)) => b,
            None => &self.pfeil,
        }
    }

    /// Bildschirmrechteck des Zeigers (für Dirty-Rects).
    pub fn zeiger_rechteck(&self) -> Clip {
        let z = self.zeigerbild();
        let (x, y) = (self.maus.x - z.hot.0, self.maus.y - z.hot.1);
        Clip { x0: x, y0: y, x1: x + 32, y1: y + 32 }
    }

    /// [`Welt::komponieren_teil`], während eines Übergangs in Streifen (Z123):
    /// Dann wird jeder Punkt mehrmals gelesen und geschrieben (Fenster, altes
    /// Bild darüber). Am Stück holte jeder Durchgang alles neu aus dem PSRAM;
    /// ein Streifen passt samt seinen Quellen in den L2-Cache.
    pub fn komponieren_bereich(&self, ziel: &mut Puffer, r: Clip) {
        const STREIFEN: i32 = 24;
        let hoch = if self.abgaenge.is_empty() && self.einblenden.is_none() { r.y1 - r.y0 } else { STREIFEN };
        let mut y = r.y0;
        while y < r.y1 {
            let bis = (y + hoch).min(r.y1);
            self.komponieren_teil(ziel, Clip { y0: y, y1: bis, ..r });
            y = bis;
        }
    }

    /// Bilder aller Fenster, die zu sehen sind (Slot, Bild): nicht minimiert
    /// und nicht noch unsichtbar vor dem Einblenden oder hinter dem alten Bild.
    pub(crate) fn sichtbare_bilder(&self) -> Vec<(usize, Bild)> {
        let bild = |&s: &usize| self.slots[s].as_ref()?.fenster.as_ref().filter(|f| !f.minimiert).map(|f| (s, f.buf.clone()));
        let mut aus: Vec<(usize, Bild)> = self.stapel.iter().filter(|&&s| !self.noch_unsichtbar(s)).filter_map(bild).collect();
        // (als Karte ist auch ein minimiertes zu sehen)
        for s in self.karten_slots() {
            if !aus.iter().any(|b| b.0 == s)
                && let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref())
            {
                aus.push((s, f.buf.clone()));
            }
        }
        aus
    }

    /// Nur das Rechteck `r` zusammensetzen (Dirty-Rect).
    pub fn komponieren_teil(&self, ziel: &mut Puffer, r: Clip) {
        self.komponieren_in(&mut Zeichner::neu(ziel), r);
    }

    /// Bildschirmzeilen ab `y` in einen bildschirmbreiten Streifen zusammensetzen.
    pub fn komponieren_streifen(&self, ziel: &mut Puffer, y: usize) {
        assert_eq!(ziel.w, self.w as usize, "Streifenbreite");
        assert!(y <= self.h as usize && ziel.h <= self.h as usize - y, "Streifen ausserhalb des Bildschirms");
        let r = Clip { x0: 0, y0: y as i32, x1: self.w, y1: y as i32 + ziel.h as i32 };
        let mut z = Zeichner::neu(ziel);
        z.oy = -(y as i32);
        self.komponieren_in(&mut z, r);
    }

    /// Dasselbe in einen Puffer, dessen Ecke am Bildschirmpunkt
    /// (−`ox`, −`oy`) liegt.
    pub(crate) fn komponieren_in(&self, z: &mut Zeichner<'_>, r: Clip) {
        self.komponieren_ueber(z, r, Vorgeholt::default());
    }

    /// Dasselbe, aber ein Teil ist schon da.
    pub(crate) fn komponieren_ueber(&self, z: &mut Zeichner<'_>, r: Clip, da: Vorgeholt<'_>) {
        z.clip = z.clip.schnitt(Clip { x0: r.x0 + z.ox, y0: r.y0 + z.oy, x1: r.x1 + z.ox, y1: r.y1 + z.oy });
        if z.clip.leer() {
            return;
        }
        let (x0, y0) = (z.clip.x0 - z.ox, z.clip.y0 - z.oy);
        let (cw, ch) = (z.clip.x1 - z.clip.x0, z.clip.y1 - z.clip.y0);
        let bedeckt = self.bedeckt(z.p.mass, x0, y0, cw, ch);
        let suchen = !da.grund && !da.alles && !self.abgaenge.is_empty();
        let deckel = da.deckel.or_else(|| if suchen { self.deckel(Clip { x0, y0, x1: x0 + cw, y1: y0 + ch }, z.p.mass, bedeckt) } else { None });
        if bedeckt.is_none() && deckel.is_none() && !da.grund {
            z.fuellen565(x0, y0, cw, ch, zu565(self.hintergrund));
            if let Some(b) = &self.hintergrund_bild {
                gemessen(Anteil::Kopieren, || z.puffer(b, 0, 0));
            }
        }
        let da = Vorgeholt { grund: da.grund && (bedeckt.is_some() || deckel.is_some()), deckel, ..da };
        self.stapel_zeichnen(z, deckel.map_or(bedeckt.unwrap_or(0), |d| d.ab), da, &|_| false, self.leuchten, self.einblenden, true);
        if let Some((y, weg)) = self.zurueckgeste {
            zurueckblase_zeichnen(z, y, weg);
        }
        // Zeiger obenauf (nur im Touchpad-Modus sichtbar)
        if self.touchpad {
            let zb = self.zeigerbild();
            let (x0, y0) = (self.maus.x - zb.hot.0, self.maus.y - zb.hot.1);
            if core::ptr::eq(zb, &self.pfeil) && !z.p.mass.eins() && !crate::thema::oldschool() {
                crate::zeiger::pfeil_zeichnen(z, x0, y0);
            } else {
                z.punktbild(x0, y0, (32, 32), 1, &mut |j, i, aus| {
                    let Some(zeile) = zb.px.get((j * 32 + i) as usize..) else { return false };
                    aus.iter_mut().zip(zeile).for_each(|(p, &c)| *p = if c >> 24 >= 128 { u32::from(zu565(c)) } else { crate::grafik::DURCHSICHTIG });
                    true
                });
            }
        }
    }

    /// Die Liste der Fenster mitten in den grössten freien Platz des Pools
    /// legen (für Tests); wo sie liegt.
    #[cfg(not(target_os = "espidf"))]
    pub fn test_slots_im_pool(&mut self) -> Option<usize> {
        use crate::bereichspool::Ort::Um;
        crate::kern_abschnitt(|| {
            let (ab, frei) = crate::bereichspool::test_groesste_luecke()?;
            // (ein Block liegt immer oben in der Lücke)
            let _oben = crate::alloc::im_pool::<u16>(frei / 4, Um(ab))?;
            let bytes = self.slots.capacity() * size_of::<Option<FadenZ>>();
            let platz = crate::alloc::im_pool::<u64>(bytes.div_ceil(8), Um(ab))?;
            let mut platz = core::mem::ManuallyDrop::new(platz);
            // SAFETY: frischer Block des Systems, gross genug und (128 Byte)
            // gerade; `KernAlloc` gibt ihn nach der Adresse zurück.
            let mut neu = unsafe { Vec::from_raw_parts(platz.as_mut_ptr().cast(), 0, self.slots.capacity()) };
            neu.append(&mut self.slots);
            self.slots = neu;
            Some(self.slots.as_ptr() as usize)
        })
    }

    #[cfg(not(target_os = "espidf"))]
    pub(crate) fn beschreibung(&self) -> String {
        let mut t = String::new();
        for &s in self.stapel.iter().rev() {
            let Some(fz) = self.slots[s].as_ref() else { continue };
            let Some(f) = fz.fenster.as_ref() else { continue };
            t += &format!("\n  {s} {} {:?} Stil {} luft {} min {} abgelegt {} unsichtbar {} fest {} Bild {:?}", fz.name, (f.x, f.y, f.w, f.h), f.stil, f.umriss(self.w).luft, f.minimiert, f.abgelegt(), self.noch_unsichtbar(s), self.fest.iter().any(|e| e.0 == s), self.bild_da(s).map(|b| (b.w, b.h, b.px.len(), b.mass)));
        }
        t += &format!("\n  Einblenden {:?} Karten {:?}", self.einblenden, self.karten);
        for a in &self.abgaenge {
            t += &format!("\n  Abgang {:?}", a.beschreibung());
        }
        t += &format!("\n  Rolle {:?} Blatt {:?}", self.rolle_slot(), self.blatt_sicht());
        t
    }

    /// Stelle im Stapel des obersten Fensters, das das Rechteck ganz bedeckt.
    fn bedeckt(&self, mass: crate::mass::Mass, x0: i32, y0: i32, cw: i32, ch: i32) -> Option<usize> {
        // Fenster sind undurchsichtige Rechtecke: ab dem obersten, das das
        // Rechteck ganz bedeckt, ist alles darunter unsichtbar (B5: beim
        // Scrollen im Browser setzt der Compositor sonst Hintergrund, Bild
        // und alle Fenster neu – und hält dabei die Sperre)
        // (Z81: bei runden Ecken gilt das nur neben den Ecken)
        let teil = Clip { x0, y0, x1: x0 + cw, y1: y0 + ch };
        self.stapel.iter().rposition(|&s| {
            self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| {
                !f.minimiert && self.steht(s, teil) && f.umriss(self.w).bedeckt((f.x, f.y, f.w, f.h), teil, mass)
            })
        })
    }

    /// Ist vom Fenster in Slot `s` im Rechteck `r` nichts zu sehen, weil dort
    /// eines davor steht, das sich nicht bewegt (eines aus `stehen_still`)?
    /// Dann muss niemand auf sein Bild warten. (Waveshare
    /// 29.12.: Packte das System das Bild des verdeckten Schreibtischs, stand
    /// auch das Fenster davor bis 0,45 s still.)
    pub(crate) fn davor_gedeckt(&self, s: usize, r: Clip, stehen_still: &[usize]) -> bool {
        // (als Karte ist auch ein verdecktes zu sehen)
        if self.karten.is_some() {
            return false;
        }
        let Some(k) = self.bedeckt(crate::mass::display(), r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0) else { return false };
        let davor = self.stapel[k];
        self.stapel.iter().position(|&x| x == s).is_some_and(|i| i < k) && stehen_still.contains(&davor)
    }

    /// Steht das Fenster in Slot `s` im Rechteck `r` schon ganz da (oder
    /// erscheint es dort gerade erst)?
    fn steht(&self, s: usize, r: Clip) -> bool {
        self.einblenden.is_none_or(|e| e.slot != s || e.deckung.voll(r))
    }

    /// Das Bild, das unter dem Rechteck `r` (auf 4 Punkte ausgerichtet) ganz
    /// allein den Grund bildet: das oberste deckende Fenster oder der
    /// Hintergrund. None: keines (einfarbig, Rand eines Bilds). Was davon
    /// unter der Kante eines Fensters verschwindet, fehlt darin. `rolle`: das
    /// Bild, das ein Inhalt mitbringt, der hier rollt.
    fn grund(&self, r: Clip, unten: Option<usize>, rolle: Option<Grund>) -> Option<Grund> {
        let g = match unten {
            Some(k) => {
                let s = self.stapel[k];
                // H6: Wo ein Inhalt rollt, liegt sein eigener Grund (oder, wo
                // er alles deckt, gleich er selbst)
                if let Some(b) = self.blatt_von(s).filter(|b| b.deckt(r)) {
                    // (dasselbe, wo eine Seite am Finger wandert)
                    b.teil(r, self.blatt_bilder(s))
                } else if rolle.is_some() {
                    rolle
                } else if self.rolle_deckt(s, r) {
                    return None;
                } else {
                    let f = self.slots[s].as_ref()?.fenster.as_ref()?;
                    if self.karten_auf(s).is_some_and(|k| self.karten_decken(k, (f.x, f.y), r)) {
                        return None;
                    }
                    match &f.gepackt {
                        Some(g) => Grund::aus_gepacktem(g, f.x, f.y, r),
                        None => Grund::von(&self.bild_von(s, f), f.x, f.y, r),
                    }
                }
            }
            None => Grund::von(self.hintergrund_bild.as_ref()?, 0, 0, r),
        }?;
        Some(match self.kantenfenster(r, unten) {
            Some((_, f)) => g.ohne(f.umriss(self.w).deckt((f.x, f.y, f.w, f.h), r, crate::mass::display())),
            None => g,
        })
    }

    /// Zu sehen sind nur Fenster: kein Übergang, kein Zeiger.
    pub(crate) fn nur_fenster(&self) -> bool {
        self.abgaenge.is_empty() && self.einblenden.is_none() && self.zurueckgeste.is_none() && !self.touchpad
    }

    /// Fertige Bilder für das Rechteck `r`: sein Grund ([`Welt::grund`]) und
    /// was darüber liegt ([`Welt::schleier`]).
    pub(crate) fn bilder(&self, r: Clip) -> Bilder {
        let unten = self.bedeckt(crate::mass::display(), r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0);
        if let Some(d) = self.deckel(r, crate::mass::display(), unten) {
            let schleier = if d.ganz_oben { None } else { self.schleier(r, d.darunter(), None, Some(&d)) };
            return Bilder { grund: self.deckel_bild(&d, r), schleier, rolle: None, allein: false, karte: None, deckel: Some(d) };
        }
        let karte = unten.and_then(|k| self.karte_teil(self.karten_auf(self.stapel[k])?, r));
        if let Some(t) = karte.as_ref().filter(|t| t.allein) {
            return Bilder { grund: Some(t.grund), schleier: None, rolle: None, allein: false, karte: Some(t.nr()), deckel: None };
        }
        let rolle = unten.and_then(|k| self.rolle_teil(self.stapel[k], r));
        let grund = self.grund(r, unten, rolle.as_ref().and_then(|t| Some(t.unten?.0)));
        let schleier = self.schleier(r, unten, rolle.as_ref().and_then(|t| t.oben), None).map(|(s, q)| match s {
            Schleier::Kante(s) if (grund.is_some() || self.liegt_gepackt(unten)) && self.direkt(r, unten, s, &q) => (Schleier::Direkt(s), q),
            _ => (s, q),
        });
        // (die Kante eines Fensters darüber zeichnet notfalls die CPU)
        let schleier = match (schleier, karte) {
            (None | Some((Schleier::Kante(_), _)), Some(t)) => Some((Schleier::Karte(t.kurz()), t.grund)),
            (s @ (None | Some((Schleier::Kante(_), _))), _) => {
                let seite = unten.map(|k| self.stapel[k]).and_then(|s| self.blatt_von(s).filter(|b| b.deckt(r))?.zweite(r, self.blatt_bilder(s)));
                seite.map(|(i, q)| (Schleier::Seite(i), q)).or(s)
            }
            (s, _) => s,
        };
        Bilder { grund, schleier, rolle: rolle.map(|t| (t.unten.map_or(Unten::Nichts, |u| u.1), t.leer)), allein: false, karte: None, deckel: None }
    }

    /// Liegt an Stelle `unten` des Stapels ein gepacktes Fenster (ohne Karten
    /// darauf)? Dann gibt es keinen Grund für die DMA. Auspacken muss die CPU
    /// aber nur, was neben dem Fenster darüber zu sehen ist: Die ganze Kachel
    /// kostete am Waveshare 13 ms je Bild (Einstellungen über dem Browser).
    fn liegt_gepackt(&self, unten: Option<usize>) -> bool {
        let Some(s) = unten.map(|k| self.stapel[k]) else { return false };
        let gepackt = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).is_some_and(|f| f.gepackt.is_some());
        gepackt && self.karten_auf(s).is_none()
    }

    /// Kann der Teil `q` des Fensters in Slot `s` gleich ins Rechteck `r`,
    /// neben dessen Grund statt darüber? Dann ist keine Ecke darin, und der
    /// Grund lässt genau diesen Teil frei. Was dazwischen liegt, zeichnet nur
    /// noch daneben ([`Welt::stapel_zeichnen`]).
    fn direkt(&self, r: Clip, unten: Option<usize>, s: usize, q: &Grund) -> bool {
        let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()) else { return false };
        let m = crate::mass::display();
        let d = f.umriss(self.w).deckt((f.x, f.y, f.w, f.h), r, m);
        let g = m.clip(r);
        let (b, h) = (g.x1 - g.x0, g.y1 - g.y0);
        let genau = (d.x0 as usize, d.y0 as usize) == q.nach && ((d.x1 - d.x0) as usize, (d.y1 - d.y0) as usize) == q.masse;
        let (oben, seite) = (d.y0 <= 0 || d.y1 >= h, d.x0 <= 0 || d.x1 >= b);
        let ein_streifen = d.x0 <= 0 && d.x1 >= b && oben || d.y0 <= 0 && d.y1 >= h && seite;
        genau && ein_streifen && self.abgaenge.iter().all(|a| self.vertritt(a)) && unten.is_none_or(|k| ![self.rolle_slot(), self.blatt_sicht().map(|b| b.0)].contains(&Some(self.stapel[k])))
    }

    /// Was vom Rechteck `r` neben dem Fenster in Slot `s` liegt, wenn es dort
    /// schon steht ([`Welt::direkt`]: ein einziger Streifen).
    fn daneben(&self, s: usize, r: Clip) -> Clip {
        let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()) else { return r };
        let l = f.umriss(self.w).luft;
        let k = Clip { x0: f.x + l, y0: f.y + l, x1: f.x + f.w - l, y1: f.y + f.h - l }.schnitt(r);
        match () {
            _ if k.leer() => r,
            _ if k.y0 > r.y0 => Clip { y1: k.y0, ..r },
            _ if k.y1 < r.y1 => Clip { y0: k.y1, ..r },
            _ if k.x0 > r.x0 => Clip { x1: k.x0, ..r },
            _ => Clip { x0: k.x1, ..r },
        }
    }

    /// Was vom Rechteck `r` über dem Fenster an Stelle `k` des Stapels frei
    /// bleibt: Deckt eines darüber (`deckt`: kommt es in Frage?) `r` bis an
    /// zwei Seiten, nur der Streifen daneben. Mehr zu zeichnen schadet nicht,
    /// das obere kommt danach. (Über die ganze Breite lassen Fenster ringsum
    /// drei Punkte frei. Dort zeichnete jedes gepackte Fenster dahinter die
    /// ganze Kachel, eines über das andere.)
    fn frei(&self, k: usize, mut r: Clip, m: crate::mass::Mass, deckt: &dyn Fn(usize) -> bool) -> Clip {
        // (krummer Massstab: nur dort schneiden, wo ein Gerätepunkt beginnt)
        let raster = if krumm(m) { 3 } else { 0 };
        for &s in self.stapel[k + 1..].iter().rev().filter(|s| deckt(**s)) {
            let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).filter(|f| !f.minimiert) else { continue };
            let u = f.umriss(self.w);
            let l = u.innen(m);
            // (ohne die Ecken: dazwischen von oben bis unten, dann quer)
            for (a, b) in [(l + u.ecken.max(), l), (l, l + u.ecken.max())] {
                let i = Clip { x0: f.x + a, y0: f.y + b, x1: f.x + f.w - a, y1: f.y + f.h - b }.schnitt(r);
                let quer = (i.x0, i.x1) == (r.x0, r.x1);
                let hoch = (i.y0, i.y1) == (r.y0, r.y1);
                match () {
                    _ if i.leer() => {}
                    _ if quer && hoch => return Clip { x1: r.x0, ..r },
                    _ if quer && i.y1 == r.y1 => r.y1 = r.y1.min(i.y0 + raster & !raster),
                    _ if quer && i.y0 == r.y0 => r.y0 = r.y0.max(i.y1 & !raster),
                    _ if hoch && i.x1 == r.x1 => r.x1 = r.x1.min(i.x0 + raster & !raster),
                    _ if hoch && i.x0 == r.x0 => r.x0 = r.x0.max(i.x1 & !raster),
                    _ => {}
                }
            }
        }
        r
    }

    /// Den Streifen `r` (höchstens eine Kachel hoch) in Stücke von höchstens
    /// `breit` Punkten schneiden, wie es der Speicher mag: Er liefert 128 Byte
    /// am Stück, und eine Kachel ist genau so breit. Beginnt sie im Bild des
    /// Fensters krumm (es wird gezogen), kostet jede Zeile zwei Zugriffe statt
    /// einen. Im Bildspeicher ist die Stelle gleichgültig, dort liegt die
    /// Kachel quer. Auch an den Kanten der Fenster wird geschnitten: Dann
    /// kommt der Grund beider Seiten aus nur einem Bild.
    pub(crate) fn schneiden(&self, r: Clip, breit: i32, aus: &mut Vec<Clip>) {
        let m = crate::mass::display();
        let mitte = (r.y0 + r.y1) / 2;
        // (x0, x1, Slot) von oben nach unten: was der Streifen in der Mitte trifft
        let mut fenster = [(0, 0, usize::MAX); 24];
        let mut n = 0;
        // H6: Rollt hier etwas, zählen die Kanten seiner Sicht, und seine
        // Bilder beginnen dort an einer geraden Stelle
        let rollt = self.laeufer().map(|l| (l, l.sicht_logisch())).filter(|(_, v)| v.y0 <= mitte && mitte < v.y1);
        // (alte Bilder, die hier noch alles verdecken: ihre Nummer ab `ALT`)
        const ALT: usize = 1 << 16;
        let alte = |n: &mut usize, fenster: &mut [(i32, i32, usize); 24], ueber: Option<usize>, ganz_oben: bool| {
            for (i, a) in self.abgaenge.iter().enumerate().rev().filter(|(_, a)| (a.ueber, a.ganz_oben()) == (ueber, ganz_oben) && !self.vertritt(a)) {
                if let Some((a, b, _)) = a.im_streifen(r).filter(|_| *n < fenster.len()) {
                    fenster[*n] = (a, b, ALT + i);
                    *n += 1;
                }
            }
        };
        alte(&mut n, &mut fenster, None, true);
        let mut offen = !self.abgaenge.is_empty();
        for &s in self.stapel.iter().rev() {
            if offen && self.ebene_von(s) <= 0 {
                offen = false;
                alte(&mut n, &mut fenster, None, false);
            }
            alte(&mut n, &mut fenster, Some(s), false);
            let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).filter(|f| !f.minimiert) else { continue };
            let u = f.umriss(self.w);
            let rand = if u == Umriss::default() { 0 } else { u.luft + 1 };
            if n < fenster.len() && f.y + rand <= mitte && mitte < f.y + f.h - rand && self.steht(s, r) {
                fenster[n] = (f.x + rand, f.x + f.w - rand, s);
                n += 1;
            }
        }
        // (dasselbe für zwei Seiten, die nebeneinander wandern)
        let seiten = self.blatt_sicht().filter(|(_, v)| v.y0 <= mitte && mitte < v.y1).and_then(|(s, v)| Some((self.blatt_von(s)?, v, self.blatt_bilder(s))));
        let mut x = r.x0;
        while x < r.x1 {
            let (mut ende, mut wer) = (r.x1, None);
            for &(a, b, s) in &fenster[..n] {
                if a <= x && x < b {
                    (ende, wer) = (ende.min(b), Some(s));
                    break;
                }
                if a > x {
                    ende = ende.min(a);
                }
            }
            let sicht = rollt.filter(|(l, v)| wer == Some(l.slot()) && x < v.x1);
            if let Some((_, v)) = sicht {
                ende = ende.min(if x < v.x0 { v.x0 } else { v.x1 });
            }
            let mut seite = None;
            if let Some((b, v, da)) = seiten.filter(|(b, v, _)| wer == Some(b.slot) && x < v.x1) {
                if x < v.x0 {
                    ende = ende.min(v.x0);
                } else {
                    let (bis, krumm) = b.schnitt(x, r.y0, da);
                    ende = ende.min(bis);
                    seite = Some(krumm);
                }
            }
            // Wie viele Punkte nach einer geraden Stelle beginnt das Bild?
            let ab = |px: *const u16, gw: usize, fx: i32, fy: i32| {
                let zeile = (m.kante(r.y0) - m.kante(fy)).max(0) as usize;
                ((px as usize / 2 + zeile * gw) as i32 & 63) + m.kante(x) - m.kante(fx)
            };
            let versatz = |q: &Puffer, fx: i32, fy: i32| ab(q.px.as_ptr(), q.gw(), fx, fy);
            // (ist es abgelegt, kommt von dort sein Hintergrundbild)
            let gepackt = wer.and_then(|s| self.slots.get(s)?.as_ref()?.fenster.as_ref()).and_then(|f| {
                let g = f.gepackt.as_deref()?;
                Some(g.grund((0, 0, 1, 1)).map_or(0, |px| ab(px.as_ptr(), g.geraet().0, f.x, f.y)))
            });
            // (nie auf ein Bild warten, in das gerade jemand zeichnet)
            let alt = wer.and_then(|s| self.abgaenge.get(s.checked_sub(ALT)?)?.im_streifen(r)).map(|(.., q)| q);
            let krumm = match wer.and_then(|s| Some((self.bild_da(s)?, self.slots.get(s)?.as_ref()?.fenster.as_ref()?))) {
                _ if alt.is_some() => alt.map_or(0, |(q, x, y)| versatz(q, x, y)),
                _ if seite.is_some() => seite.unwrap_or(0),
                _ if sicht.is_some_and(|(_, v)| x >= v.x0) => sicht.map_or(0, |(l, _)| l.krumm(m.kante(x), m.kante(r.y0))),
                _ if gepackt.is_some() => gepackt.unwrap_or(0),
                Some((q, f)) => versatz(q, f.x, f.y),
                None => self.hintergrund_bild.as_ref().map_or(0, |b| versatz(b, 0, 0)),
            };
            let gerade = (128 - (krumm & 63)) * 4 / m.viertel();
            let bis = ende.min(x + if gerade > breit { gerade - breit } else { gerade }.max(1));
            aus.push(Clip { x0: x, x1: bis, ..r });
            x = bis;
        }
    }

    /// Beginnt oder endet im Streifen `r` ein Fenster?
    pub(crate) fn kante_in(&self, r: Clip) -> bool {
        let darin = |y: i32| r.y0 < y && y < r.y1;
        self.slots.iter().flatten().filter_map(|f| f.fenster.as_ref()).any(|f| !f.minimiert && (darin(f.y) || darin(f.y + f.h)))
    }

    /// Wo das Rechteck `r` (höchstens eine Kachel) in zwei Stücke übereinander
    /// zerfallen soll: an der Kante des obersten Fensters, das fast alles
    /// davon deckt, wenn dort noch eines liegt oder erscheint. Drei Bilder
    /// bringt die DMA keinem Stück; so genügt dem grösseren eines, und die CPU
    /// kopiert nur im schmalen.
    pub(crate) fn teilen(&self, r: Clip) -> Option<i32> {
        let m = crate::mass::display();
        let (mut n, mut wo) = (i32::from(!self.nur_fenster()), None);
        for &s in self.stapel.iter().rev().filter(|&&s| self.steht(s, r)) {
            let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()).filter(|f| !f.minimiert) else { continue };
            let (k, u) = ((f.x, f.y, f.w, f.h), f.umriss(self.w));
            if u.bedeckt(k, r, m) {
                break;
            }
            if (Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h }).schnitt(r).leer() {
                continue;
            }
            n += 1;
            let l = u.innen(m);
            let (oben, unten) = ((f.y + l + 3) & !3, (f.y + f.h - l) & !3);
            let (y, teil) = if r.y0 < oben { (oben, Clip { y0: oben, ..r }) } else { (unten, Clip { y1: unten, ..r }) };
            if wo.is_none() && 2 * (teil.y1 - teil.y0) >= r.y1 - r.y0 && u.bedeckt(k, teil, m) {
                wo = Some(y);
            }
        }
        wo.filter(|_| n > 1)
    }

    /// Das Fenster, das vom Rechteck `r` den grössten Teil deckt, aber nicht
    /// alles, über dem an Stelle `unten` des Stapels.
    fn kantenfenster(&self, r: Clip, unten: Option<usize>) -> Option<(usize, &Fenster)> {
        self.stapel[unten.map_or(0, |k| k + 1)..]
            .iter()
            .filter(|&&s| self.steht(s, r))
            .filter_map(|&s| Some((s, self.slots[s].as_ref()?.fenster.as_ref().filter(|f| !f.minimiert)?)))
            .map(|(s, f)| (Clip { x0: f.x, y0: f.y, x1: f.x + f.w, y1: f.y + f.h }.schnitt(r), s, f))
            .filter(|(t, ..)| !t.leer())
            .max_by_key(|(t, ..)| t.flaeche())
            .map(|(_, s, f)| (s, f))
    }

    /// Der Teil des Rechtecks `r`, den das grösste Fenster darin füllt, wenn
    /// seine Kante hindurchläuft.
    fn kante(&self, r: Clip, unten: Option<usize>) -> Option<(Schleier, Grund)> {
        let m = crate::mass::display();
        // (wo sein Inhalt rollt, braucht es sein Bild nicht)
        let (s, f) = self.kantenfenster(r, unten).filter(|k| !self.rolle_deckt(k.0, r) && !k.1.abgelegt())?;
        let bild = self.bild_von(s, f);
        // krummer Massstab: Ein eckiges Fenster kann auf dem Schirm einen
        // Punkt grösser sein als sein Bild, das ergänzt nur `Zeichner::puffer`
        let passt = |ab: i32, n: i32, g: usize| m.kante(ab + n) - m.kante(ab) <= g as i32;
        if f.umriss(self.w) == Umriss::default() && !(passt(f.x, bild.w as i32, bild.gw()) && passt(f.y, bild.h as i32, bild.gh())) {
            return None;
        }
        // (die Luft ringsum gehört nicht dazu: Sie bleibt Hintergrund)
        let l = f.umriss(self.w).luft;
        let nur = Clip { x0: l, y0: l, x1: bild.w as i32 - l, y1: bild.h as i32 - l };
        Some((Schleier::Kante(s), Grund::teil(&bild, f.x, f.y, r, Some(nur))?))
    }

    /// Das Bild, das gerade halb durchsichtig über dem Rechteck `r` oder
    /// einem Teil davon liegt (auf 4 Punkte ausgerichtet): Fenster, das
    /// erscheint, oder altes Bild, das verschwindet. Ohne Schleier der Teil
    /// des Fensters, dessen Kante hindurchläuft. `rolle`: Inhalt, der hier
    /// über seinen Grund rollt. `deckel`: altes Bild, das alles darunter
    /// verdeckt.
    fn schleier(&self, r: Clip, unten: Option<usize>, rolle: Option<Grund>, deckel: Option<&Deckel>) -> Option<(Schleier, Grund)> {
        if let Some(e) = self.einblenden.filter(|e| !e.deckung.nichts(r) && !e.deckung.voll(r))
            && let Some(f) = self.slots.get(e.slot).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref()).filter(|f| !f.minimiert)
            && let y = f.y + einblenden_weg(f, e.deckung)
            && !(Clip { x0: f.x, y0: y, x1: f.x + f.w, y1: y + f.h }).schnitt(r).leer()
            // (liegt ein deckendes Fenster darüber, zeichnet es niemand)
            && unten.is_none_or(|k| self.stapel.iter().position(|&s| s == e.slot).is_some_and(|p| p > k))
        {
            if f.abgelegt() {
                return None;
            }
            let bild = self.bild_von(e.slot, f);
            if f.umriss(self.w) == Umriss::default() && rand_ergaenzt(&bild, (f.x, y), r) {
                return None;
            }
            return Some((Schleier::Fenster(e.slot), Grund::teil(&bild, f.x, y, r, None)?));
        }
        self.abgang_schleier(r, deckel).or(rolle.map(|q| (Schleier::Rolle, q))).or_else(|| self.kante(r, unten))
    }

    /// Fenster ab Stelle `ab` des Stapels von unten nach oben zeichnen, ohne
    /// das in Slot `ohne`; `da.grund`: Das Bild des ersten steht schon da,
    /// `leuchten` = Knopf unter dem Finger, `blende` =
    /// Fenster, das gerade erscheint, `abgaenge`: samt den alten Bildern.
    #[allow(clippy::too_many_arguments)]
    fn stapel_zeichnen(&self, z: &mut Zeichner<'_>, ab: usize, da: Vorgeholt<'_>, ohne: &dyn Fn(usize) -> bool, leuchten: Option<Leuchten>, blende: Option<Einblenden>, abgaenge: bool) {
        // geschlossene Programmfenster: unter dem ersten Dienst der oberen
        // Ebenen (Taskleiste, Tastatur)
        let hier = Clip { x0: z.clip.x0 - z.ox, y0: z.clip.y0 - z.oy, x1: z.clip.x1 - z.ox, y1: z.clip.y1 - z.oy };
        let mut offen = abgaenge && !self.abgaenge.is_empty() && match da.deckel {
            Some(d) if d.ueber.is_none() => !d.ganz_oben,
            _ => self.stapel.get(ab).is_none_or(|&s| self.ebene_von(s) <= 0),
        };
        // Steht ein Fenster schon im Ziel, bleibt es, was darunter liegt,
        // zeichnet nur daneben
        let alles = z.clip;
        let mut steht = da.schleier.and_then(|(s, _)| if let Schleier::Direkt(s) = s { Some((s, self.daneben(s, hier))) } else { None });
        let deckt = |s: usize| !ohne(s) && blende.is_none_or(|e| e.slot != s || e.deckung.voll(hier));
        for (k, &s) in self.stapel[ab..].iter().enumerate().filter(|(_, s)| !ohne(**s)) {
            steht = steht.filter(|v| v.0 != s);
            z.clip = steht.map_or(alles, |(_, r)| r.verschoben(z.ox, z.oy));
            if offen && self.ebene_von(s) > 0 {
                offen = false;
                self.abgaenge_zeichnen(z, None, false, da);
            }
            if !da.alles && ![self.rolle_slot(), self.blatt_sicht().map(|b| b.0)].contains(&Some(s)) && self.karten_auf(s).is_none() {
                z.clip = z.clip.schnitt(self.frei(ab + k, hier, z.p.mass, &deckt).verschoben(z.ox, z.oy));
            }
            if let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref())
                && !f.minimiert
            {
                let blende = blende.filter(|e| e.slot == s && !e.deckung.voll(hier));
                // H6: Wo ein Inhalt rollt, zählt nicht das Bild des Fensters
                let rolle = self.rolle_auf(s, z).filter(|_| blende.is_none());
                // (sein altes Bild verdeckt alles, was es hier zeigt)
                let darunter = k == 0 && da.deckel.is_some_and(|d| d.ueber == Some(s));
                let schon = da.grund && k == 0 && da.deckel.is_none();
                let (eigen, leer) = da.rolle.filter(|_| k == 0).unwrap_or_default();
                let eigen = if schon { eigen } else { Unten::Nichts };
                let seiten = self.blatt_von(s).filter(|_| blende.is_none());
                let nur_seiten = seiten.is_some_and(|b| b.deckt(hier));
                let karten = self.karten_auf(s);
                match blende {
                    _ if darunter || rolle.is_some_and(|r| r.1) || nur_seiten || karten.is_some_and(|k| self.karten_decken(k, (f.x, f.y), hier)) => {}
                    // Im Ziel steht nur, was in der Sicht liegt
                    _ if eigen != Unten::Nichts => {
                        if let Some((r, _)) = rolle {
                            ausserhalb(z, &self.bild_von(s, f), (f.x, f.y), r.auf_schirm());
                        }
                    }
                    _ if schon => {
                        if let Some(g) = &f.gepackt {
                            gemessen(Anteil::Auspacken, || g.darueber(z, f.x, f.y));
                        }
                    }
                    Some(e) if e.deckung.nichts(hier) => continue,
                    Some(e) if da.ist(Schleier::Fenster(s)) && f.umriss(self.w).bedeckt((f.x, f.y + einblenden_weg(f, e.deckung), f.w, f.h), hier, z.p.mass) => da.mischen(z, e.deckung),
                    Some(e) => self.fenster_blenden(z, s, f, e.deckung, da.bild(Schleier::Fenster(s))),
                    None => self.fenster_einsetzen(z, s, f, f.y, da.bild(Schleier::Kante(s)), da.ist(Schleier::Direkt(s)), true),
                }
                if let Some((r, _)) = rolle.filter(|_| !darunter) {
                    let inhalt = da.bild(Schleier::Rolle).filter(|_| k == 0);
                    gemessen(Anteil::Rollen, || r.zeichnen(z, (f.x, f.y), Geholt { unten: eigen, inhalt, leer, ins_fenster: false }));
                }
                if let Some(b) = seiten.filter(|_| !darunter) {
                    let steht = match nur_seiten {
                        true if schon => Steht::Unterlage,
                        true => Steht::Nichts,
                        false => Steht::Fenster,
                    };
                    let geholt = da.schleier.and_then(|(s, px)| if let Schleier::Seite(i) = s { Some((i, px)) } else { None });
                    gemessen(Anteil::Rollen, || self.blatt_zeichnen(z, b, f, steht, geholt));
                }
                if let Some(k) = karten.filter(|_| !darunter) {
                    let geholt = da.schleier.and_then(|(s, px)| if let Schleier::Karte(t) = s { Some((t, px)) } else { None });
                    gemessen(Anteil::Rollen, || self.karten_zeichnen(z, k, (f.x, f.y), da.karte, geholt));
                }
                if abgaenge && !self.abgaenge.is_empty() {
                    self.abgaenge_zeichnen(z, Some(s), false, da);
                }
                if blende.is_none() {
                    self.aufsatz_zeichnen(z, s, rolle.is_some());
                }
                // (klingt über dem alten wie über dem neuen Bild aus)
                if let Some(l) = leuchten.filter(|l| l.slot == s && rolle.is_none()) {
                    let (x, y, b, h) = l.lage;
                    if !hier.schnitt(Clip { x0: f.x + x, y0: f.y + y, x1: f.x + x + b, y1: f.y + y + h }).leer() {
                        leuchten_zeichnen(z, f, &l, self.slots[s].as_ref().is_some_and(|fz| fz.neuzeichnen_seit.is_none()));
                    }
                }
            }
        }
        z.clip = alles;
        if offen {
            self.abgaenge_zeichnen(z, None, false, da);
        }
        if abgaenge {
            self.abgaenge_zeichnen(z, None, true, da);
        }
    }

    /// Bild des Fensters `f` in Slot `s`: schon für das ganze Bild gesperrt
    /// ([`Welt::fest`]) oder jetzt.
    pub(crate) fn bild_von<'a>(&'a self, s: usize, f: &'a Fenster) -> Gesperrt<'a> {
        match self.bild_da(s) {
            Some(p) => Gesperrt::Fest(p),
            None => Gesperrt::Jetzt(gemessen(Anteil::WartenBild, || f.bild())),
        }
    }

    /// Dasselbe, wenn dafür nichts zu sperren ist: Es ist schon gesperrt, oder
    /// an der Stelle des Fensters steht noch sein altes Bild (dann stört es
    /// nicht, dass sein Programm gerade zeichnet).
    pub(crate) fn bild_da(&self, s: usize) -> Option<&Puffer> {
        // SAFETY: Die Adresse gilt, solange `fest` gefüllt ist: Der Halter hat
        // das Bild gesperrt und die Welt mit ihm (kacheln.rs).
        let fest = self.fest.iter().find(|e| e.0 == s).map(|e| unsafe { &*(e.1 as *const Puffer) });
        fest.or_else(|| self.altes_bild(s))
    }

    /// Fenster `f` (Slot `s`) mit Schatten und Ecken auf Höhe `y`; `da` = was
    /// von ihm ins Ziel gehört, schon an seiner Stelle ([`Welt::kante`]);
    /// `steht`: Es ist sogar schon im Ziel ([`Welt::direkt`]); `fest`: Es
    /// erscheint nicht gerade, der Rahmen kommt also über seine Seite.
    #[allow(clippy::too_many_arguments)]
    fn fenster_einsetzen(&self, z: &mut Zeichner<'_>, s: usize, f: &Fenster, y: i32, da: Option<&[u16]>, steht: bool, fest: bool) {
        let u = f.umriss(self.w);
        // Neben dem Fenster (nur sein Schatten) braucht es sein Bild nicht:
        // Vielleicht zeichnet das Programm gerade hinein, dann stünde das
        // ganze Gerät so lange still
        let hier = Clip { x0: z.clip.x0 - z.ox, y0: z.clip.y0 - z.oy, x1: z.clip.x1 - z.ox, y1: z.clip.y1 - z.oy };
        let darin = !hier.schnitt(Clip { x0: f.x, y0: y, x1: f.x + f.w, y1: y + f.h }).leer();
        let bild = darin.then(|| self.bild_von(s, f));
        let bild = bild.as_deref().map(|b| Quelle::von(b, f.gepackt.as_deref()));
        if u == Umriss::default() {
            match (bild, da) {
                (None, _) => {}
                _ if steht => {}
                (Some(Quelle::Bild(b)), None) => gemessen(Anteil::Kopieren, || z.puffer(b, f.x, y)),
                (Some(b), _) => gemessen(if da.is_some() { Anteil::Rand } else { Anteil::Auspacken }, || quelle_mischen(z, b, f.x, y, u, Deckung::Gleich(32), None, da, true)),
            }
        } else {
            let (b, h) = (f.w, f.h);
            let staerke = crate::thema::farben().schatten;
            let staerke = if self.aktiv() == Some(s) { staerke } else { staerke / 2 };
            // Unten endet er vor der Taskleiste: Sie malt den Hintergrund
            // darüber und schnitte ihn gerade ab. (In Stufen, damit nicht jeder
            // Punkt beim Ziehen eine neue Tafel braucht)
            let frei = self.arbeitsflaeche.3 + 1 - (f.y + h - u.luft);
            let n = (frei * SCHATTEN / (SCHATTEN + SCHATTEN_VERSATZ)).clamp(0, SCHATTEN) / 6 * 6;
            let r = if u.luft == 0 { ECKE_FREI } else { ECKE_BREIT };
            // Reicht ein schwebendes Fenster bis zur Taskleiste (Uhr), bleibt
            // seitlich ein schmaler: Weiss auf weissen Widgets hätte es sonst
            // keinen Rand
            let (n, tiefer) = if n == 0 && u.luft == 0 && frei >= 0 { (6, frei - 6) } else { (n, n * SCHATTEN_VERSATZ / SCHATTEN) };
            if n > 0 {
                gemessen(Anteil::Schatten, || z.schatten(f.x + u.luft, y + u.luft, b - 2 * u.luft, h - 2 * u.luft, r, n, tiefer, staerke));
            }
            if let Some(bild) = bild.filter(|_| !steht) {
                let u = if fest { self.umriss_darunter(s, f, u) } else { u };
                let was = match (&bild, da) {
                    (_, Some(_)) => Anteil::Rand,
                    (Quelle::Gepackt(_), None) => Anteil::Auspacken,
                    (Quelle::Bild(_), None) => Anteil::Kopieren,
                };
                gemessen(was, || quelle_mischen(z, bild, f.x, y, u, Deckung::Gleich(32), None, da, true));
            }
        }
    }

    /// Z81: dasselbe zum Teil durchsichtig über dem, was schon da steht –
    /// in Streifen, damit wenig Untergrund gemerkt werden muss. `da` = sein
    /// Bild an der Stelle im Ziel, an die es gehört.
    fn fenster_blenden(&self, z: &mut Zeichner<'_>, s: usize, f: &Fenster, deckung: Deckung, da: Option<&[u16]>) {
        const STREIFEN: i32 = 24;
        let weg = einblenden_weg(f, deckung);
        let clip = z.clip;
        let (m, gw) = (z.p.mass, z.p.gw());
        let (ox, oy) = (m.kante(z.ox), m.kante(z.oy));
        let (x0, x1) = (m.kante(clip.x0.max(0)) as usize, m.kante(clip.x1.max(0)) as usize);
        // (im Raster der Kachel und ausgerichtet wie sie)
        let mut unten = vec![crate::glas::NULL; (gw * m.kante(STREIFEN + 1) as usize).div_ceil(8)];
        let unten = crate::glas::Acht::punkte_mut(&mut unten);
        let mut y = clip.y0.max(0);
        while y < clip.y1 && x0 < x1 {
            let bis = (y + STREIFEN).min(clip.y1);
            let zeilen = || (m.kante(y) as usize..m.kante(bis) as usize).zip(0..);
            for (zy, i) in zeilen() {
                let a = zy * gw;
                unten[i * gw + x0..i * gw + x1].copy_from_slice(&z.p.px[a + x0..a + x1]);
            }
            z.clip = Clip { y0: y, y1: bis, ..clip };
            self.fenster_einsetzen(z, s, f, f.y + weg, da, false, false);
            let (y0, y1) = (m.kante(y), m.kante(bis));
            let ziel = &mut z.p.px[y0 as usize * gw + x0..];
            deckung.felder(Clip { x0: x0 as i32 - ox, y0: y0 - oy, x1: x1 as i32 - ox, y1: y1 - oy }, |x, (zy, schritt, n), a| {
                let (ziel, unten) = (&mut ziel[zy * gw + x.start..], &unten[zy * gw + x0 + x.start..]);
                if a.is_multiple_of(4) {
                    // (dieselben Mittelwerte, wenn beide Seiten tauschen)
                    return crate::grafik::mischen_feld(ziel, unten, schritt * gw, x.len(), n, 32 - a.min(32));
                }
                for i in 0..n {
                    let ab = i * schritt * gw;
                    crate::grafik::mischen_zeile_ueber(&mut ziel[ab..ab + x.len()], &unten[ab..], a);
                }
            });
            y = bis;
        }
        z.clip = clip;
    }

    /// Z81: Was am Bildschirmpunkt (`x`, `y`) liegt, in `ziel` zeichnen – ohne
    /// das Fenster in Slot `ohne` und ohne das Aufleuchten unter dem Finger
    /// (Untergrund für Glas: das Bild bleibt stehen, solange das Glas offen ist).
    /// Nur die Zeilen `von..bis` von `ziel` (auf 4 Punkte ausgerichtet).
    pub fn untergrund(&self, ziel: &mut Puffer, x: i32, y: i32, ohne: Option<usize>, (von, bis): (i32, i32)) {
        let mut z = Zeichner::neu(ziel);
        let (w, h) = (z.p.w as i32, z.p.h as i32);
        z.clip = z.clip.schnitt(Clip { x0: 0, y0: von, x1: w, y1: bis });
        // (unter dem Bild nicht erst eine Farbe: am Board 10 ms für ein Menü)
        let verdeckt = |b: &Puffer| x >= 0 && y >= 0 && x + w <= b.w as i32 && y + h <= b.h as i32;
        if !self.hintergrund_bild.as_ref().is_some_and(|b| verdeckt(b)) {
            z.fuellen565(0, 0, w, h, zu565(self.hintergrund));
        }
        (z.ox, z.oy) = (-x, -y);
        if let Some(b) = &self.hintergrund_bild {
            z.puffer(b, 0, 0);
        }
        // Eine Bildschirmtastatur, die eben verschwindet, bliebe sonst im Glas
        // einer Auswahl stehen, die im selben Moment aufgeht
        let tastatur = !self.tastatur_manuell.unwrap_or(self.textfeld_vorn());
        // (und eine Mitteilung liegt über allem: Sie geht vor dem Glas)
        let weg = |s: usize| Some(s) == ohne || self.slots[s].as_ref().is_some_and(|f| f.name == "@notify" || tastatur && f.name == "@tastatur");
        self.stapel_zeichnen(&mut z, 0, Vorgeholt::default(), &weg, None, None, false);
    }

    /// Z100: Fenster und Knopf fürs Zurückgehen: das oberste Menü oder das
    /// aktive Programm.
    pub(crate) fn zurueckziel(&self) -> Option<(usize, u32)> {
        let aktiv = self.aktiv();
        let kommt_in_frage = |s: usize| aktiv == Some(s) || self.ebene_von(s) > 0;
        self.stapel.iter().rev().copied().filter(|&s| kommt_in_frage(s)).find_map(|s| {
            let fz = self.slots[s].as_ref()?;
            fz.fenster.as_ref().filter(|f| !f.minimiert)?;
            // das aktive Programm entscheidet: was darunter liegt, nicht mehr
            (fz.zurueck != 0 || aktiv == Some(s)).then_some((s, fz.zurueck))
        }).filter(|z| z.1 != 0)
    }

    pub fn zurueck_da(&self) -> bool {
        !crate::thema::oldschool() && self.zurueckziel().is_some()
    }

    /// Blase am Rand zeigen (`y`, Weg) oder wegnehmen.
    pub fn zurueck_zeigen(&mut self, neu: Option<(i32, i32)>) {
        if neu == self.zurueckgeste {
            return;
        }
        for (y, _) in [core::mem::replace(&mut self.zurueckgeste, neu), neu].into_iter().flatten() {
            let r = BLASE / 2 + 9;
            self.markiere(Clip { x0: 0, y0: y - r, x1: blase_x(ZURUECK_WEG) + r, y1: y + r });
        }
        wecken();
    }

    /// Zurück, als hätte man den Knopf angetippt.
    pub fn zurueck(&mut self) {
        if let Some((s, id)) = self.zurueckziel() {
            self.zurueck_druecken(s, id);
        }
    }

    pub(crate) fn zurueck_druecken(&mut self, s: usize, id: u32) {
        if let Some(fz) = self.slots[s].as_mut()
            && fz.gedrueckte_knoepfe.len() < KNOPF_PUFFER
        {
            fz.gedrueckte_knoepfe.push_back(id << 8);
            // (wie ein Tipp: die neue Seite blendet über)
            fz.knopf_um = Some(crate::zeit::nanos());
        }
        wecken();
    }

    /// Z81: Finger liegt auf (Tippen oder Halten, kein Wischen) bzw. ist weg:
    /// den Knopf darunter hervorheben. Bei jedem Abtasten zu rufen, auch
    /// ohne Finger (Nachleuchten).
    pub fn leuchten_setzen(&mut self, p: Option<(i32, i32)>, jetzt: u64) {
        match p {
            // (nicht im Stil „KolibriOS“: dort war es nie so)
            Some((x, y)) => {
                crate::vorrat::finger(|| {
                    let s = self.fenster_bei(x, y)?;
                    let fz = self.slots[s].as_ref().filter(|f| f.startet || crate::abgang::an())?;
                    let f = fz.fenster.as_ref().filter(|f| fz.startet || matches!(f.stil, 3 | 4))?;
                    let knopf = self.knopf_an(s, f, x - f.x, y - f.y).filter(|k| !k.system).is_some();
                    (knopf && fz.vorrat_umsonst < crate::vorrat::UMSONST).then(|| {
                        wecken();
                        fz.tid
                    })
                });
                let neu = self.fenster_bei(x, y).filter(|_| !crate::thema::oldschool() && self.neben_klappe(x, y).is_none()).and_then(|s| {
                    let f = self.slots[s].as_ref()?.fenster.as_ref()?;
                    let (slot, (lage, feld)) = (s, match self.knopf_zu_sehen(s, f, x - f.x, y - f.y, jetzt) {
                        Some(k) => {
                            // (ein Rand ohne Leuchten um einen Knopf, etwa um
                            // das Feld eines Reiters: dann leuchtet der)
                            let innen = || self.knopf_zu_sehen(s, f, x - f.x, k.y + k.h / 2, jetzt).filter(|i| i.id == k.id && !i.kein_rahmen);
                            let k = if k.kein_rahmen { innen()? } else { k };
                            (k.w * k.h <= LEUCHTEN_MAX).then_some(((k.x, k.y, k.w, k.h), None))?
                        }
                        None if self.slots[s].as_ref().is_some_and(|fz| self.noch_leer(s, fz)) => None?,
                        None => f.tippfelder.iter().rev().find_map(|t| Some((t.bei(x - f.x, y - f.y)?, Some(t.rund))))?,
                    });
                    // (derselbe Knopf unter demselben Finger bleibt, wie er ist)
                    let schon = self.leuchten.filter(|l| (l.slot, l.lage, l.los) == (slot, lage, None));
                    Some(schon.unwrap_or_else(|| {
                        // (das Feld eines Reiters liegt in einem Rand ohne Leuchten)
                        let reiter = f.knoepfe.iter().any(|k| k.kein_rahmen && (k.x, k.w) == (lage.0, lage.2));
                        let kapsel = reiter || f.bild_frei().is_some_and(|p| kapsel(&p, lage));
                        let hell = match &f.gepackt {
                            Some(g) => crate::dunkel::helligkeit(crate::grafik::von565(g.punkt((lage.0 + 6).clamp(0, f.w - 1), (lage.1 + lage.3 / 2).clamp(0, f.h - 1)))) > 120,
                            None => f.bild_frei().map_or(!crate::thema::farben().dunkel, |p| heller_grund(&p, lage)),
                        };
                        Leuchten { slot, lage, hell, los: None, deckung: leuchten_voll(hell), feld, kapsel }
                    }))
                });
                let wer = |l: Option<Leuchten>| l.map(|l| (l.slot, l.lage, l.los));
                if wer(neu) != wer(self.leuchten) {
                    self.leuchten_markieren();
                    self.leuchten = neu;
                    self.leuchten_markieren();
                }
            }
            None => {
                if let Some(l) = self.leuchten.as_mut().filter(|l| l.los.is_none()) {
                    l.los = Some(jetzt);
                }
                self.leuchten_takt(jetzt);
                crate::vorrat::finger_weg(true);
            }
        }
    }

    /// Im Fenster in Slot `s` leuchtet nichts mehr (es geht weg, oder darin
    /// gleitet etwas).
    pub(crate) fn leuchten_ende(&mut self, s: usize) {
        if self.leuchten.is_some_and(|l| l.slot == s) {
            self.leuchten_markieren();
            self.leuchten = None;
        }
    }

    /// Der Finger tippt nicht mehr (er wischt, zieht oder hielt): sofort aus,
    /// nachleuchten soll nur ein kurzer Tipp.
    pub fn leuchten_aus(&mut self) {
        crate::vorrat::finger_weg(false);
        self.leuchten_markieren();
        self.leuchten = None;
    }

    /// Z81: Den Knopf nach dem Loslassen ausklingen lassen (vor jedem Bild).
    pub fn leuchten_takt(&mut self, jetzt: u64) {
        let Some(l) = self.leuchten else { return };
        let Some(los) = l.los else { return };
        let deckung = leuchten_rest(l.hell, jetzt.saturating_sub(los));
        if deckung == l.deckung {
            return;
        }
        // (nur die erste Stufe ist eine Antwort auf eine Berührung, siehe
        // `ANDERES`)
        let vorher = ANDERES.load(std::sync::atomic::Ordering::Relaxed) || l.deckung == leuchten_voll(l.hell);
        self.leuchten_markieren();
        self.leuchten = (deckung > 0).then_some(Leuchten { deckung, ..l });
        ANDERES.store(vorher, std::sync::atomic::Ordering::Relaxed);
    }

    fn leuchten_markieren(&mut self) {
        if let Some(l) = self.leuchten
            && let Some(f) = self.slots.get(l.slot).and_then(|f| f.as_ref()).and_then(|f| f.fenster.as_ref())
        {
            let (x, y) = (f.x + l.lage.0, f.y + l.lage.1);
            self.markiere(Clip { x0: x, y0: y, x1: x + l.lage.2, y1: y + l.lage.3 });
        }
    }

    /// Bildschirm zusammensetzen (ein Weg für Vollbild und Dirty-Rects).
    /// Ist `p` so gross wie der Bildschirm?
    pub fn passt(&self, p: &Puffer) -> bool {
        (p.w, p.h, p.mass) == (self.w as usize, self.h as usize, crate::mass::display())
    }

    pub fn komponieren(&self, ziel: &mut Puffer) {
        self.komponieren_teil(ziel, Clip { x0: 0, y0: 0, x1: self.w, y1: self.h });
    }

    /// Den Streifen des Bildschirms ab Zeile `y` zusammensetzen, so hoch wie
    /// `ziel` (so breit wie der Bildschirm); false, wenn `ziel` nicht passt.
    /// `y` liegt auf dem Raster, auf dem der Massstab aufgeht (4 Punkte).
    pub fn komponieren_ab(&self, ziel: &mut Puffer, y: i32) -> bool {
        let passt = ziel.mass == crate::mass::display() && ziel.w as i32 == self.w && y >= 0 && y % 4 == 0 && y + ziel.h as i32 <= self.h;
        if passt {
            let bis = y + ziel.h as i32;
            let mut z = Zeichner::neu(ziel);
            z.oy = -y;
            self.komponieren_in(&mut z, Clip { x0: 0, y0: y, x1: self.w, y1: bis });
        }
        passt
    }

    /// Dasselbe, ohne auf ein Programm zu warten, das gerade zeichnet: dann
    /// auch false. Der Aufrufer hält die Welt gesperrt, und so lange stünden
    /// Anzeige und Eingabe (Waveshare 28.12., Fernbedienung offen: 449 ms).
    pub(crate) fn komponieren_wenn_frei(&mut self, ziel: &mut Puffer, y: i32) -> bool {
        let mut bilder = self.sichtbare_bilder();
        bilder.extend(self.blatt_neues());
        let (frei, besetzt) = bilder_sperren(&bilder);
        if !besetzt.is_empty() {
            return false;
        }
        self.fest = frei.iter().map(|(s, g)| (*s, &**g as *const Puffer as usize)).collect();
        self.rolle_quelle();
        let da = self.komponieren_ab(ziel, y);
        self.fest.clear();
        self.rolle_quelle();
        da
    }

    // ---------------------------------------------------------- Eingabe

    /// Z125: Liegt (x, y) neben dem obersten offenen Menü (Startmenü,
    /// Kontextmenü, Ordner, Karte)? Dann gilt ein Druck nur ihm – es schliesst
    /// sich, und darunter geschieht nichts. Was darüber liegt (seine eigenen
    /// Dialoge), Taskleiste, Tastatur und andere Fenster der oberen Ebenen
    /// bleiben bedienbar; im Stil „KolibriOS“ geht der Tipp wie früher durch.
    fn neben_klappe(&self, x: i32, y: i32) -> Option<usize> {
        if crate::thema::oldschool() {
            return None;
        }
        let i = self.klappe_oben()?;
        match self.fenster_bei(x, y) {
            Some(s) if self.stapel[i..].contains(&s) => None,
            Some(s) if self.ebene_von(s) >= 1 && !self.slots[s].as_ref().is_some_and(|f| f.klappe) => None,
            _ => Some(self.stapel[i]),
        }
    }

    /// Zeiger an (x, y) mit Tastenzustand `tasten` (Bit 0 links, 1 rechts, 2 Mitte).
    pub fn maus(&mut self, x: i32, y: i32, tasten: u32) {
        let x = x.clamp(0, self.w - 1);
        let y = y.clamp(0, self.h - 1);
        let alt = self.maus.tasten;
        let gedrueckt = tasten & !alt;
        let los = alt & !tasten;
        let bewegt = x != self.maus.x || y != self.maus.y;
        if self.touchpad && bewegt {
            let alt = self.zeiger_rechteck();
            self.markiere(alt);
        }
        self.maus.x = x;
        self.maus.y = y;
        if self.touchpad && bewegt {
            let neu = self.zeiger_rechteck();
            self.markiere(neu);
        }
        self.maus.tasten = tasten;
        if gedrueckt != 0 {
            self.nur_klappe = self.neben_klappe(x, y);
        }
        if gedrueckt & 3 != 0 && self.nur_klappe.is_none() {
            if let Some(s) = self.fenster_bei(x, y) {
                if self.ebene_von(s) >= -1 {
                    self.aktivieren(s);
                }
                // Z116: Das Programm wartet auf eine Antwort – die Frage bleibt
                // oben, und ein Tipp daneben gilt ihm nicht
                let frage = self.frage_vor(s);
                if let Some(d) = frage {
                    self.aktivieren(d);
                }
                let jetzt = crate::zeit::nanos();
                if let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref())
                    && let Some(k) = self.knopf_zu_sehen(s, f, x - f.x, y - f.y, jetzt)
                    && (frage.is_none() || k.system)
                {
                    self.druck = Some((s, k.id, tasten, (k.x, k.y, k.w, k.h)));
                    self.tipp_um = MESSEN.load(core::sync::atomic::Ordering::Relaxed).then_some(jetzt);
                } else if frage.is_none() && gedrueckt & 1 != 0 {
                    self.leer_getippt(s, (x, y), jetzt);
                }
            }
        }
        if los != 0
            && let Some((s, id, t, (kx, ky, kw, kh))) = self.druck
            && los & t != 0
        {
            self.druck = None;
            let noch_drin = self.slots[s]
                .as_ref()
                .and_then(|f| f.fenster.as_ref())
                .is_some_and(|f| (kx..kx + kw).contains(&(x - f.x)) && (ky..ky + kh).contains(&(y - f.y)));
            if noch_drin {
                // Schliessen mit offener Frage: erst die Frage
                let s = if id == 1 { self.frage_vor(s).unwrap_or(s) } else { s };
                if id == 0xFFFF {
                    let alt = self.fenster_rechteck(s);
                    // mit der Frage davor, sonst bliebe sie allein stehen
                    for s in self.frage_vor(s).into_iter().chain([s]) {
                        self.minimieren(s, None);
                    }
                    // Z19: wie Funktion 18.22 – Taskleiste sofort, Kopf des
                    // neu aktiven Fensters aktiv zeichnen
                    self.liste_geaendert();
                    if let Some(a) = self.aktiv() {
                        self.rahmen_frisch(a);
                    }
                    self.direkt_beschaedigt(alt);
                    if let Some(aktiv) = self.aktiv() {
                        self.direkt_beschaedigt(self.fenster_rechteck(aktiv));
                    }
                } else if let Some(fz) = self.slots[s].as_mut()
                    && fz.gedrueckte_knoepfe.len() < KNOPF_PUFFER
                {
                    fz.knopf_melden(id << 8 | (t & !1 & 0xFF));
                    fz.knopf_um = Some(crate::zeit::nanos());
                }
            }
        }
        if gedrueckt != 0 || los != 0 {
            BERUEHRT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        if bewegt || gedrueckt != 0 || los != 0 {
            let aktiv = self.aktiv();
            // Über einem System-Fenster der obersten Ebene (Tastatur, Taskleiste,
            // Kontextmenü) gehört die Maus nur diesem – wie in KolibriOS, wo das
            // angeklickte Fenster aktiv würde und die anderen nichts merken.
            let system = self.fenster_bei(x, y).filter(|&s| self.ebene_von(s) >= 1);
            // Die App-Übersicht, die Karte der Glas-Insel und die
            // Schnelleinstellungen schliessen bei einem Druck auf die
            // Taskleiste: nur den müssen sie erfahren. Ein Tipp auf das
            // Sperrbild oder eine Mitteilung darüber geht sie nichts an
            // (Review 22.12.: „Entsperren“ liegt über „Alle schliessen“).
            let dienst = system.and_then(|s| self.slots[s].as_ref()).map_or("", |f| f.name.as_str());
            let leiste = matches!(dienst, "@taskbar" | "@insel");
            // Ein Kontextmenü oder Ordner schliesst dort auch, ebenso beim
            // Tippen auf der Bildschirmtastatur: Sonst läge es über dem, was
            // aufgeht, und die Buchstaben erschienen erst nach dem Schliessen
            let tastatur = dienst == "@tastatur";
            let klappt = leiste || tastatur;
            let fragen: [u32; 2] = {
                let mut n = self.slots.iter().flatten().filter(|f| f.rueckfrage && f.fenster.is_some()).map(|f| f.pid);
                [n.next().unwrap_or(0), n.next().unwrap_or(0)]
            };
            let fragen = if crate::thema::oldschool() { [0; 2] } else { fragen };
            // (ein Menü über der Frage gehört zu ihr)
            let menue = self.klappe_oben().map(|i| self.stapel[i]).filter(|&s| self.frage_vor(s).is_none());
            // Druck neben einem Menü: bis zum Loslassen erfährt nur dieses davon
            let nur = self.nur_klappe.filter(|_| gedrueckt | los | tasten != 0);
            for (s, fz) in self.slots.iter_mut().enumerate() {
                let Some(fz) = fz else { continue };
                // wartet das Programm auf eine Antwort, erfährt nur die Frage davon
                if gedrueckt != 0 && fragen.contains(&fz.pid) && !fz.rueckfrage && menue != Some(s) {
                    continue;
                }
                if nur.is_some_and(|k| k != s) {
                    continue;
                }
                // Ging unter dem Finger die Bildschirmtastatur auf, erfährt das
                // Programm trotzdem, dass er weg ist: Sonst hielte sein
                // Eingabefeld den nächsten Tipp für denselben
                let seiner = los != 0 && core::mem::take(&mut fz.hat_druck) && tastatur;
                let erfaehrt = seiner || klappt && fz.klappe || leiste && matches!(fz.name.as_str(), "@uebersicht" | "@inselkarte" | "@schnell" | "@menu");
                if system.is_some_and(|sy| sy != s) && !erfaehrt && nur != Some(s) {
                    continue;
                }
                let inaktiv_sperre = fz.maske & 0x8000_0000 != 0 && aktiv != Some(s);
                let aussen = fz.maske & 0x4000_0000 != 0
                    && !fz.fenster.as_ref().is_some_and(|f| f.enthaelt(x, y));
                if !inaktiv_sperre && !aussen {
                    if gedrueckt != 0 {
                        let frei = fz.druck_lagen.iter().position(Option::is_none).unwrap_or(3);
                        fz.druck_lagen[frei] = Some((x, y, gedrueckt & 7));
                        fz.hat_druck = true;
                    }
                    fz.maus_ev = true;
                    let dazu = (gedrueckt & 7) << 8 | (los & 7) << 16;
                    fz.maus_ereignisse |= dazu;
                    fz.maus_neu |= dazu;
                }
            }
        }
        wecken();
    }

    /// Slot des Fensters, dessen Kopf (Titelleiste ohne Systemknöpfe) bei
    /// (x, y) liegt – nur Skin-Fenster der Ebene 0.
    /// Neben einem offenen Menü keiner: Der Finger schliesst nur das Menü.
    pub fn kopf_bei(&self, x: i32, y: i32) -> Option<usize> {
        self.titel_bei(x, y).filter(|t| !t.1).map(|t| t.0)
    }

    /// Dasselbe samt den Knöpfen darin; true: auf einem davon.
    pub(crate) fn titel_bei(&self, x: i32, y: i32) -> Option<(usize, bool)> {
        if self.neben_klappe(x, y).is_some() {
            return None;
        }
        let s = self.fenster_bei(x, y)?;
        let f = self.slots[s].as_ref()?.fenster.as_ref()?;
        let (lx, ly) = (x - f.x, y - f.y);
        let im_kopf = matches!(f.stil, 3 | 4) && ly < self.skin.hoehe && f.ebene == 0;
        let auf_knopf = f.knoepfe.iter().any(|k| lx >= k.x && ly >= k.y && lx < k.x + k.w && ly < k.y + k.h);
        im_kopf.then_some((s, auf_knopf))
    }

    /// Liegt (x, y) in der Zeichenfläche des obersten Fensters an dieser
    /// Stelle (und nicht auf einem Knopf)?
    pub fn zeichenflaeche_bei(&self, x: i32, y: i32) -> bool {
        let Some(s) = self.fenster_bei(x, y) else { return false };
        let Some(f) = self.slots[s].as_ref().and_then(|f| f.fenster.as_ref()) else { return false };
        let (lx, ly) = (x - f.x, y - f.y);
        if self.rolle_knopf(s, lx, ly).is_some() {
            // (gerollt: Dort liegt jetzt etwas anderes)
            return false;
        }
        let auf_knopf = f.knoepfe.iter().any(|k| lx >= k.x && ly >= k.y && lx < k.x + k.w && ly < k.y + k.h);
        !f.minimiert && !auf_knopf && [f.zeichenflaeche, f.zeichenflaeche2].into_iter().flatten().any(|(zx, zy, zw, zh)| lx >= zx && ly >= zy && lx < zx + zw && ly < zy + zh)
    }

    /// Hat das Programm den Druck auf sein Eingabefeld oder Kästchen bei
    /// (x, y) noch nicht gesehen? Beide fragen nur, ob die Taste unten ist.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn druck_wartet(&self, x: i32, y: i32) -> bool {
        let Some(fz) = self.fenster_bei(x, y).and_then(|s| self.slots[s].as_ref()) else { return false };
        fz.maus_ev && fz.maske & 32 != 0 && fz.fenster.as_ref().is_some_and(|f| f.tippfelder.iter().any(|t| t.anzahl == (1, 1) && t.bei(x - f.x, y - f.y).is_some()))
    }

    /// Z129: Slot des Fensters bei (x, y), wenn es die Finger selbst nimmt.
    pub fn finger_fenster(&self, x: i32, y: i32) -> Option<usize> {
        self.fenster_bei(x, y).filter(|&s| self.slots[s].as_ref().is_some_and(|f| f.finger_selbst))
    }

    /// Z129: Finger an ein solches Fenster melden (Lage auf dem Schirm).
    pub fn finger(&mut self, s: usize, nr: usize, was: FingerArt, x: i32, y: i32) {
        // (wie in `maus`: Wer weitertippt, will das Menü darüber nicht mehr)
        if was == FingerArt::Auf
            && let Some(f) = self.klappe_oben().and_then(|i| self.slots[self.stapel[i]].as_mut())
        {
            (self.maus.x, self.maus.y) = (x, y);
            f.maus_ev = true;
            f.maus_ereignisse |= 1 << 8;
            f.maus_neu |= 1 << 8;
        }
        let Some(fz) = self.slots.get_mut(s).and_then(Option::as_mut).filter(|f| f.finger_selbst) else { return };
        let (x, y) = fz.fenster.as_ref().map_or((x, y), |f| (x - f.x, y - f.y));
        // eine Bewegung ersetzt die vorige desselben Fingers
        if was == FingerArt::Bewegt
            && let Some(l) = fz.finger.back_mut().filter(|l| l.nr == nr && l.was == FingerArt::Bewegt)
        {
            (l.x, l.y) = (x, y);
        } else if fz.finger.len() < 64 || was == FingerArt::Zu {
            fz.finger.push_back(Finger { nr, was, x, y });
            fz.finger_offen = true;
        }
        if was != FingerArt::Bewegt {
            BERUEHRT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        wecken();
    }

    /// Fenster um (dx, dy) verschieben (Titelleiste ziehen). Unbewegliche
    /// und maximierte Fenster bleiben; die Titelleiste bleibt erreichbar.
    pub fn verschieben(&mut self, s: usize, dx: i32, dy: i32) {
        let (sw, sh, unten) = (self.w, self.h, self.arbeitsflaeche.3);
        let hoehe = self.skin.hoehe;
        let alt = self.fenster_schmutz(s);
        // Steht statt des Fensters noch sein altes oder ein leeres Bild da,
        // geht es mit: Das Programm malt vielleicht gerade
        let bild = self.abgaenge.iter().position(|a| a.ueber == Some(s) && self.vertritt(a)).map(|i| (i, 0));
        let Some(f) = self.slots[s].as_mut().and_then(|f| f.fenster.as_mut()) else { return };
        if f.unbeweglich || f.vor_max.is_some() {
            return;
        }
        // 60 Punkte Titel neben den Knöpfen (bis zu denen am rechten Rand
        // liess sich ein Fenster nach links schieben und dann nicht mehr
        // fassen) und nie hinter die Taskleiste
        let titel = f.knoepfe.iter().filter(|k| k.system).map(|k| k.x).min().unwrap_or(f.w);
        f.x = f.x.saturating_add(dx).max(60 - titel).min(sw - 60);
        lage_neu();
        f.y = f.y.saturating_add(dy).min(sh.min(unten + 1) - hoehe).max(0);
        self.gezogen = Some(Zug { slot: s, bis: crate::zeit::nanos() + ZUG_RUHE_NS, bewegt: true });
        self.rolle_mitziehen(s);
        self.leeres_mitnehmen(s, bild);
        self.markiere(alt);
        self.markiere_fenster(s);
        let neu = self.fenster_rechteck(s);
        if alt != neu { self.direkt_beschaedigt(alt.vereinigung(neu)); }
        let neu = self.fenster_schmutz(s);
        self.markiere(neu);
    }

    /// Der Finger liegt auf der Titelleiste und zieht vielleicht gleich.
    pub fn greifen(&mut self, s: usize) {
        let frei = |f: &Fenster| !f.unbeweglich && f.vor_max.is_none();
        if self.slots.get(s).and_then(|f| f.as_ref()?.fenster.as_ref()).is_some_and(frei) {
            self.gezogen = Some(Zug { slot: s, bis: crate::zeit::nanos() + ZUG_RUHE_NS, bewegt: false });
        }
    }

    /// Der Finger hat das Fenster losgelassen. Hat er es bewegt, wartet das
    /// Programm noch einen Augenblick: Wer nachfasst, zieht gleich weiter.
    pub fn verschieben_ende(&mut self) {
        const NACHFASSEN_NS: u64 = 250_000_000;
        self.gezogen = self.gezogen.take().filter(|z| z.bewegt).map(|z| Zug { bis: z.bis.min(crate::zeit::nanos() + NACHFASSEN_NS), ..z });
        wecken();
    }

    /// Hängt das Fenster in Slot `s` gerade am Finger? (Ruht der Finger lange
    /// darauf, darf das Programm wieder malen.)
    pub(crate) fn wird_gezogen(&self, s: usize) -> bool {
        self.zieht_eines() && self.gezogen.as_ref().is_some_and(|z| z.slot == s)
    }

    /// Hängt gerade irgendein Fenster am Finger?
    pub(crate) fn zieht_eines(&self) -> bool {
        self.gezogen.as_ref().is_some_and(|z| crate::zeit::nanos() < z.bis)
    }

    /// Maximieren bzw. wiederherstellen (Doppeltipp auf die Titelleiste).
    /// Neue Grösse → Redraw-Ereignis an das Programm.
    pub fn maximieren_umschalten(&mut self, s: usize) {
        self.gezogen = None;
        let (l, o, r, u) = self.arbeitsflaeche;
        let direkt = self.direkt_redraw_aktiv;
        let skin = self.skin.clone();
        let titel_farbe = self.titel_farbe();
        let alt = self.fenster_schmutz(s);
        let leer = self.leeres_bild(s);
        self.aktivieren(s);
        let Some(fz) = self.slots[s].as_mut() else { return };
        let Some(f) = fz.fenster.as_mut() else { return };
        if f.stil == 4 || f.unbeweglich {
            return; // feste Grösse
        }
        let vorher = f.vor_max;
        let (x, y, w, h) = match f.vor_max.take() {
            Some(v) => v,
            None => {
                f.vor_max = Some((f.x, f.y, f.w, f.h));
                (l, o, r - l + 1, u - o + 1)
            }
        };
        let buf = if direkt {
            Puffer::neu(0, 0, 0)
        } else {
            let Some(buf) = Puffer::versuche(w as usize, h as usize, f.arbeit & 0xFF_FFFF, crate::prozess::fenster_frei()) else {
                f.vor_max = vorher;
                return;
            };
            buf
        };
        f.x = x;
        f.y = y;
        f.w = w;
        f.h = h;
        f.bild_setzen(buf);
        f.umriss_rahmen = f.umriss(self.w);
        if !direkt {
            fenster_zeichnen(f, &mut f.bild(), &skin, true, titel_farbe);
        }
        fz.redraw = true;
        self.leeres_mitnehmen(s, leer);
        self.markiere(alt);
        self.markiere_fenster(s);
        self.direkt_beschaedigt(alt.vereinigung(self.fenster_rechteck(s)));
        wecken();
    }

    /// Zoom-Geste an das aktive Fenster (Faktor in Tausendstel, Mittelpunkt).
    pub fn zoom(&mut self, faktor_tausendstel: u32, mx: i32, my: i32) {
        if let Some(fz) = self.aktiv().and_then(|s| self.slots[s].as_mut()) {
            let z = u64::from(fz.zoom.0) * u64::from(faktor_tausendstel) / 1000;
            fz.zoom = (z.clamp(1, 1_000_000) as u32, mx, my);
            fz.maus_ev = true;
        }
        wecken();
    }

    /// Rollrad/Wischen: an das aktive Fenster (Funktion 37.7).
    pub fn scroll(&mut self, dx: i32, dy: i32) {
        // H6: Das Rad rollt das Programm selbst, vom jetzigen Stand aus
        if dy != 0
            && let Some(s) = self.scroll_ziel()
        {
            self.rolle_abbrechen(s);
        }
        if let Some(fz) = self.scroll_ziel().and_then(|s| self.slots[s].as_mut()) {
            fz.maus_ereignisse |= if dy != 0 { 1 << 15 } else { 0 } | if dx != 0 { 1 << 23 } else { 0 };
            fz.scroll_x = self.maus.x;
            fz.scroll.0 += dx;
            fz.scroll.1 += dy;
            fz.maus_ev = true;
        }
        wecken();
    }

    /// Wischen um (dx, dy) Bildpunkte; `neu` = der Finger beginnt eben. Wer
    /// nur Schritte kennt, bekommt sie je [`SCROLL_SCHRITT`] Punkte.
    pub fn scroll_px(&mut self, dx: i32, dy: i32, neu: bool) {
        let Some(fz) = self.scroll_ziel().and_then(|s| self.slots[s].as_mut()) else { return };
        fz.rad_umsonst = if neu { 0 } else { fz.rad_umsonst.saturating_add(1) };
        if neu {
            fz.wisch_nr = fz.wisch_nr.wrapping_add(1);
            if !fz.px_rollen {
                fz.scroll_px = (0, 0);
            }
        }
        fz.scroll_x = self.maus.x;
        fz.scroll_px.0 += dx;
        fz.scroll_px.1 += dy;
        if fz.px_rollen {
            fz.maus_ereignisse |= if dy != 0 { 1 << 15 } else { 0 } | if dx != 0 { 1 << 23 } else { 0 };
            fz.maus_ev = true;
            wecken();
            return;
        }
        let (sx, sy) = (fz.scroll_px.0 / SCROLL_SCHRITT, fz.scroll_px.1 / SCROLL_SCHRITT);
        if sx != 0 || sy != 0 {
            fz.scroll_px.0 -= sx * SCROLL_SCHRITT;
            fz.scroll_px.1 -= sy * SCROLL_SCHRITT;
            self.scroll(sx, sy);
        }
    }

    /// Knopf bei (x, y) im Fenster `f` (Slot `s`), auch in einem Inhalt, der
    /// gerade gerollt ist.
    pub(crate) fn knopf_an(&self, s: usize, f: &Fenster, x: i32, y: i32) -> Option<Knopf> {
        match self.rolle_knopf(s, x, y) {
            Some(k) => k,
            None => knopf_bei(f, x, y).cloned(),
        }
    }

    /// Dasselbe für jemanden, der auf den Schirm schaut: Zeichnet das
    /// Programm gerade neu (höchstens [`NEUZEICHNEN_HALTEN_NS`], Review Q2:
    /// nicht für immer) oder steht dort noch sein altes Bild, gelten auch die
    /// alten Knöpfe.
    fn knopf_zu_sehen(&self, s: usize, f: &Fenster, x: i32, y: i32, jetzt: u64) -> Option<Knopf> {
        let leer = self.slots[s].as_ref().is_some_and(|fz| self.noch_leer(s, fz));
        // (im leeren Fenster sind es nur die der Titelleiste)
        self.knopf_an(s, f, x, y).filter(|k| k.system || !leer).or_else(|| {
            let seit = self.slots[s].as_ref()?.neuzeichnen_seit?;
            let alt = jetzt.saturating_sub(seit) < NEUZEICHNEN_HALTEN_NS || self.altes_bild_davor(s);
            if let Some((l, weg)) = self.rolle_wandert_bei(s, x, y) {
                return crate::rollflaeche::knopf_gewandert(&f.knoepfe_vorher, l, weg, x, y).filter(|_| alt);
            }
            f.knoepfe_vorher.iter().rev().filter(|_| alt).find(|k| k.enthaelt(x, y)).cloned()
        })
    }

    /// Was ein Tipp bei (x, y) träfe: Faden und Slot des Fensters, Knopf darin
    /// (0 = keiner), dazu das aktive Fenster.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn tippziel(&self, x: i32, y: i32) -> Tippziel {
        let slot = self.fenster_bei(x, y);
        let knopf = slot.and_then(|s| {
            let f = self.slots[s].as_ref()?.fenster.as_ref()?;
            self.knopf_zu_sehen(s, f, x - f.x, y - f.y, crate::zeit::nanos())
        });
        Tippziel { faden: slot.and_then(|s| self.slots[s].as_ref()).map_or(0, |f| f.tid), slot, knopf: knopf.map_or(0, |k| k.id), aktiv: self.aktiv() }
    }

    /// Wem ein Wisch gilt (Slot).
    fn scroll_ziel(&self) -> Option<usize> {
        self.scroll_ziel_bei(self.maus.x, self.maus.y)
    }

    /// Dasselbe für einen Wisch, der bei (x, y) beginnt.
    pub(crate) fn scroll_ziel_bei(&self, x: i32, y: i32) -> Option<usize> {
        if let Some(k) = self.neben_klappe(x, y) {
            return Some(k);
        }
        // Z86: Wischen, das auf einer Leiste beginnt (Taskleiste, Glas-Insel;
        // Z110: oder auf dem Desktop), gehört ihr, wenn sie darauf hört –
        // sonst dem aktiven Fenster
        let leiste = self
            .fenster_bei(x, y)
            .filter(|&s| !crate::thema::oldschool() && self.ebene_von(s) != 0 && self.slots[s].as_ref().is_some_and(|f| f.maske & 32 != 0 && !f.finger_selbst));
        leiste.or_else(|| self.aktiv())
    }

    /// Taste an das aktive Fenster: `code` = Rückgabewert von Funktion 2
    /// (al=0, ah=ASCII, Bits 16–23 Scancode).
    pub fn taste(&mut self, code: u32) {
        if let Some(fz) = self.aktiv().and_then(|s| self.slots[s].as_mut())
            && fz.tasten.len() < 120
        {
            fz.tasten.push_back(code);
        }
        wecken();
    }

    /// Z75: Platz in der Tastenschlange des aktiven Fensters (ohne aktives
    /// Fenster gehen Tasten ohnehin verloren: voller Platz).
    pub fn tasten_frei(&mut self) -> usize {
        self.aktiv().and_then(|s| self.slots[s].as_ref()).map_or(120, |fz| 120usize.saturating_sub(fz.tasten.len()))
    }

    /// Z75: Zeichnet sich ein sichtbares Fenster innerhalb seiner begrenzten
    /// Redraw-Frist neu? Sein Bild ist dann erst halb fertig.
    pub fn zeichnet_gerade(&self, jetzt_ns: u64) -> bool {
        self.slots.iter().flatten().any(|f| f.neuzeichnen_seit.is_some_and(|t| jetzt_ns.saturating_sub(t) < f.direkt_redraw.grenze_ns()) && f.fenster.as_ref().is_some_and(|w| !w.minimiert))
    }
}

/// Q2.2: So lange hält der Bildschirm ein Fenster zurück, dessen Programm
/// neu zeichnet (danach zeigt er es trotzdem). Reichlich: Am Waveshare braucht
/// ein grosses Fenster bis 230 ms, unter Last mehr. Mit 100 ms war dann kurz
/// ein halbes Bild zu sehen, etwa jede Minute die Sperre ohne Uhr.
pub const NEUZEICHNEN_HALTEN_NS: u64 = 400_000_000;

/// Zustand einer angeforderten vollständigen Neuzeichnung im Direktmodus.
#[derive(Default)]
pub struct DirektRedraw {
    grenze_ns: u64,
    pending: bool,
    depth: u32,
    full_depth: Option<u32>,
    again: bool,
    since_ns: u64,
    warned: bool,
    transaction_since_ns: u64,
    partial_hold_since_ns: Option<u64>,
    partial_warned: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektRedrawStand {
    Fertig,
    Warten,
    Abgelaufen { warnen: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirektRedrawEnde {
    NichtBegonnen,
    InArbeit,
    Fertig,
    Erneut,
}

impl DirektRedraw {
    pub(crate) fn grenze_setzen(&mut self, grenze_ns: u64) {
        self.grenze_ns = grenze_ns;
    }

    fn grenze_ns(&self) -> u64 {
        if self.grenze_ns == 0 { NEUZEICHNEN_HALTEN_NS } else { self.grenze_ns }
    }

    pub fn anfordern(&mut self, jetzt_ns: u64) {
        if !self.pending || self.warned || (self.full_depth.is_some() && !self.again) {
            self.since_ns = jetzt_ns;
            self.warned = false;
        }
        self.pending = true;
        if self.full_depth.is_some() {
            self.again = true;
        }
    }

    /// Beginnt eine vollständige oder partielle Transaktion.
    pub fn beginnen(&mut self, jetzt_ns: u64, vollstaendig: bool) -> Result<(), &'static str> {
        let depth = self.depth;
        self.depth = depth.checked_add(1).ok_or("redraw nesting limit exceeded")?;
        if depth == 0 {
            self.transaction_since_ns = jetzt_ns;
        }
        if vollstaendig && self.full_depth.is_none() {
            if !self.pending {
                self.pending = true;
                self.since_ns = jetzt_ns;
                self.warned = false;
            }
            self.full_depth = Some(depth);
            self.again = false;
        }
        Ok(())
    }

    pub fn beenden(&mut self) -> DirektRedrawEnde {
        if self.depth == 0 {
            return DirektRedrawEnde::NichtBegonnen;
        }
        self.depth -= 1;
        if self.full_depth != Some(self.depth) {
            return DirektRedrawEnde::InArbeit;
        }
        self.full_depth = None;
        if self.again {
            self.again = false;
            DirektRedrawEnde::Erneut
        } else {
            self.pending = false;
            DirektRedrawEnde::Fertig
        }
    }

    pub fn stand(&mut self, jetzt_ns: u64) -> DirektRedrawStand {
        if !self.pending {
            if self.depth == 0 {
                self.partial_hold_since_ns = None;
                self.partial_warned = false;
                DirektRedrawStand::Fertig
            } else {
                let seit = *self.partial_hold_since_ns.get_or_insert(self.transaction_since_ns);
                if jetzt_ns.saturating_sub(seit) < self.grenze_ns() {
                    DirektRedrawStand::Warten
                } else {
                    let warnen = !self.partial_warned;
                    self.partial_warned = true;
                    DirektRedrawStand::Abgelaufen { warnen }
                }
            }
        } else if jetzt_ns.saturating_sub(self.since_ns) < self.grenze_ns() {
            DirektRedrawStand::Warten
        } else {
            let warnen = !self.warned;
            self.warned = true;
            DirektRedrawStand::Abgelaufen { warnen }
        }
    }
}
/// Wischweg je Rollschritt (logische Punkte).
pub const SCROLL_SCHRITT: i32 = 12;

/// Höchstens so viele gedrückte Knöpfe warten je Faden (wie die
/// Tastenwarteschlange begrenzt, falls ein Programm nie abholt).
const KNOPF_PUFFER: usize = 32;

fn knopf_bei(f: &Fenster, x: i32, y: i32) -> Option<&Knopf> {
    f.knoepfe.iter().rev().find(|k| k.enthaelt(x, y))
}

impl Knopf {
    pub(crate) fn enthaelt(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Fensterbild `buf` ohne die Luft ringsum an (x, y), mit weichen Ecken und
/// Deckung über dem, was da steht; `nur` = nur dieser Teil des
/// Fensters, `da` = seine Punkte schon an ihrer Stelle im Ziel. `saum`: auch
/// die halben Punkte der Rundungen (nicht über demselben Fenster, das sie
/// schon gezeichnet hat – zweimal gemischt wären sie zu kräftig).
#[allow(clippy::too_many_arguments)]
pub(crate) fn fenster_mischen(z: &mut Zeichner<'_>, buf: &Puffer, x: i32, y: i32, u: Umriss, deckung: Deckung, nur: Option<Clip>, da: Option<&[u16]>, saum: bool) {
    quelle_mischen(z, Quelle::Bild(buf), x, y, u, deckung, nur, da, saum);
}

/// Woraus ein Fenster zu zeichnen ist: sein Bild oder, wenn es abgelegt ist,
/// das gepackte.
#[derive(Clone, Copy)]
pub(crate) enum Quelle<'a> {
    Bild(&'a Puffer),
    Gepackt(&'a Gepackt),
}

impl<'a> Quelle<'a> {
    /// Das Bild `b`, wenn es `gepackt` nicht gibt.
    pub(crate) fn von(b: &'a Puffer, gepackt: Option<&'a Gepackt>) -> Quelle<'a> {
        gepackt.map_or(Quelle::Bild(b), Quelle::Gepackt)
    }

    pub(crate) fn mass(self) -> crate::mass::Mass {
        match self {
            Quelle::Bild(b) => b.mass,
            Quelle::Gepackt(g) => g.mass,
        }
    }

    /// Breite und Höhe in logischen Punkten.
    pub(crate) fn logisch(self) -> (i32, i32) {
        match self {
            Quelle::Bild(b) => (b.w as i32, b.h as i32),
            Quelle::Gepackt(g) => (g.w as i32, g.h as i32),
        }
    }

    /// `n` Punkte der Zeile `y` ab `x` (Gerätepunkte); ausgepackt wird in
    /// `platz`.
    pub(crate) fn zeile<'b>(self, y: usize, x: usize, n: usize, platz: &'b mut Vec<u16>) -> &'b [u16]
    where
        'a: 'b,
    {
        match self {
            Quelle::Bild(b) => &b.px[y * b.gw() + x..][..n],
            Quelle::Gepackt(g) => {
                platz.resize(n, 0);
                g.zeile(y, x, platz);
                platz
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn quelle_mischen(z: &mut Zeichner<'_>, buf: Quelle<'_>, x: i32, y: i32, u: Umriss, deckung: Deckung, nur: Option<Clip>, da: Option<&[u16]>, saum: bool) {
    let (w, h) = match buf {
        Quelle::Bild(b) => (b.w as i32, b.h as i32),
        Quelle::Gepackt(g) => (g.w as i32, g.h as i32),
    };
    let m = buf.mass();
    let l = u.luft;
    // im eigenen Raster des Fensters, wie es auch sein Rahmen benutzt
    let mut innen = m.clip(Clip { x0: l, y0: l, x1: w - l, y1: h - l });
    if matches!(buf, Quelle::Gepackt(_)) && u == Umriss::default() {
        // (auf dem Schirm ist es vielleicht einen Punkt grösser, siehe
        // `Welt::kante`; den ergänzt `Gepackt::zeile`)
        (innen.x1, innen.y1) = (m.kante(x + w) - m.kante(x), m.kante(y + h) - m.kante(y));
    }
    let teil = nur.map_or(innen, |n| m.clip(n).schnitt(innen));
    let e = u.ecken;
    let e = Ecken { ol: m.laenge(e.ol), or: m.laenge(e.or), ur: m.laenge(e.ur), ul: m.laenge(e.ul) };
    z.geraet(|g, lage| {
        debug_assert_eq!(m, lage.mass, "Fenster in fremdem Massstab");
        fenster_zeilen(g, buf, (lage.x(x), lage.y(y)), innen, teil, e, deckung, da, saum);
    });
}

/// Alles in Gerätepunkten: Teil `teil` des Bilds, dessen Ursprung bei (x, y)
/// liegt; `innen` = der Kasten mit den Ecken `e`.
#[allow(clippy::too_many_arguments)]
fn fenster_zeilen(z: &mut Zeichner<'_>, buf: Quelle<'_>, (x, y): (i32, i32), innen: Clip, teil: Clip, e: Ecken, deckung: Deckung, da: Option<&[u16]>, saum: bool) {
    let s = z.sichtbar(x + teil.x0, y + teil.y0, teil.x1 - teil.x0, teil.y1 - teil.y0);
    if s.leer() || deckung == Deckung::Gleich(0) {
        return;
    }
    z.beruehrt = z.beruehrt.vereinigung(s);
    let (w, h) = (innen.x1 - innen.x0, innen.y1 - innen.y0);
    let (qx, qy) = (s.x0 - z.ox - x, s.y0 - z.oy - y);
    let (n, mut platz) = ((s.x1 - s.x0) as usize, Vec::new());
    // Spalten ab dem ersten sichtbaren Punkt, in Bildschirmzeile `sy`
    let (sx, sy) = (s.x0 - z.ox, s.y0 - z.oy);
    let decken = |sy: i32, von: usize, ziel: &mut [u16], quelle: &[u16]| {
        let x0 = sx + von as i32;
        deckung.zeile(sy, x0, x0 + ziel.len() as i32, |r, a| crate::grafik::mischen_zeile(&mut ziel[r.clone()], &quelle[r], a));
    };
    // (die meisten Kacheln liegen neben den Ecken: dort nur Zeilen kopieren)
    let u0 = qx - innen.x0;
    let neben = u0 >= e.ol.max(e.ul) && u0 + s.x1 - s.x0 <= w - e.or.max(e.ur);
    let gerade = e.ol.max(e.or)..h - e.ul.max(e.ur);
    let mut naechste = s.y0;
    while naechste < s.y1 {
        let yy = naechste;
        let j = yy - s.y0;
        let zeile = qy + j;
        let v = zeile - innen.y0;
        let ab = yy as usize * z.p.w + s.x0 as usize;
        // Neben den Ecken und schon in derselben Kachel: am Stück
        if let Some(da) = da.filter(|_| neben || gerade.contains(&v)) {
            let bis = if neben { s.y1 } else { s.y1.min(yy + gerade.end - v) };
            let w = z.p.w;
            deckung.felder(Clip { x0: sx, y0: sy + j, x1: sx + s.x1 - s.x0, y1: sy + bis - s.y0 }, |x, (y, schritt, n), a| {
                let ab = ab + y * w + x.start;
                crate::grafik::mischen_feld(&mut z.p.px[ab..], &da[ab..], schritt * w, x.len(), n, a);
            });
            naechste = bis;
            continue;
        }
        naechste += 1;
        let ziel = &mut z.p.px[ab..][..n];
        if let Quelle::Gepackt(g) = buf
            && deckung == Deckung::Gleich(32)
            && (neben || gerade.contains(&v))
        {
            // (gleich dorthin, wo es hingehört, wenn es geht Feld für Feld)
            let bis = if neben { s.y1 } else { s.y1.min(yy + gerade.end - v) };
            let w = z.p.w;
            if g.rechteck(zeile as usize..(zeile + bis - yy) as usize, (qx as usize, n), &mut z.p.px[ab..], w) {
                naechste = bis;
            } else {
                g.zeile(zeile as usize, qx as usize, &mut z.p.px[ab..][..n]);
            }
            continue;
        }
        let quelle = match da {
            Some(da) => &da[ab..][..n],
            None => buf.zeile(zeile as usize, qx as usize, n, &mut platz),
        };
        let sy = sy + j;
        if neben || gerade.contains(&v) {
            decken(sy, 0, ziel, quelle);
            continue;
        }
        let n = quelle.len() as i32;
        // Ecken nur in den Zeilen, in denen es welche gibt, und darin nur am
        // Rand der Rundung; dazwischen am Stück, davor nichts
        let dy = v.min(h - 1 - v);
        let (rl, rr) = if v < h / 2 { (e.ol, e.or) } else { (e.ul, e.ur) };
        let ((l0, l1), (r0, r1)) = (crate::grafik::eckensaum(dy, rl), crate::grafik::eckensaum(dy, rr));
        let halb = w / 2;
        let (von, bis) = (l1.min(halb), (w - r1).max(halb));
        let spalte = |u: i32| (u - u0).clamp(0, n);
        for i in (spalte(l0)..spalte(von)).chain(spalte(bis)..spalte(w - r0)).filter(|_| saum) {
            let u = u0 + i;
            let (dx, r) = if u < halb { (u, rl) } else { (w - 1 - u, rr) };
            let p = &mut ziel[i as usize];
            *p = crate::grafik::mischen565(*p, quelle[i as usize], deckung.bei(sx + i, sy) * crate::grafik::eckendeckung(dx, dy, r) / 32);
        }
        let (von, bis) = (spalte(von) as usize, spalte(bis) as usize);
        decken(sy, von, &mut ziel[von..bis], &quelle[von..bis]);
    }
}

/// Den offenen Rahmen des Fensters in Slot `s` zeichnen
/// ([`Welt::aktivieren_mit`]), ohne dabei die Welt zu sperren. Malt sein
/// Programm gerade, holt es ihn selbst nach ([`Welt::rahmen_nachholen`]).
pub(crate) fn rahmen_nachziehen(s: usize) {
    crate::prozess::kern_abschnitt(|| {
        let mut g = welt();
        let Some(w) = g.as_mut() else { return };
        let (breite, skin, farbe, aktiv) = (w.w, w.skin.clone(), w.titel_farbe(), w.aktiv() == Some(s));
        let davor = w.umriss_gezeichnet(s);
        let Some(f) = w.slots.get_mut(s).and_then(|f| f.as_mut()).and_then(|f| f.fenster.as_mut()).filter(|f| f.rahmen_offen) else { return };
        let abbild = f.abbild();
        let Some(mut p) = abbild.bild_frei() else { return };
        f.rahmen_offen = false;
        f.umriss_rahmen = f.umriss(breite);
        drop(g);
        im_griff();
        rahmen_zeichnen(&abbild, &mut p, &skin, aktiv);
        kopf_zeichnen(&abbild, &mut p, &skin, aktiv, farbe);
        drop(p);
        let mut g = welt();
        let Some(w) = g.as_mut() else { return };
        if w.aktiv().is_some_and(|a| a == s) != aktiv {
            w.rahmen_frisch(s);
        } else {
            w.rahmen_ist_neu(s, davor);
            w.ecken_neu(s);
        }
        // (neuer Titel, während das Bild hier gesperrt war)
        w.rahmen_nachholen(s);
    });
}

/// Rahmen zeichnen, deren Programme gerade beschäftigt sind
/// ([`Welt::rahmen_abgeben`]).
pub(crate) fn rahmen_ausstehende() {
    let liste = crate::prozess::kern_abschnitt(|| mit_welt(|w| core::mem::take(&mut w.rahmen_liste)));
    liste.into_iter().flatten().for_each(rahmen_nachziehen);
}

/// Ab diesem Weg geht das Wischen vom Rand beim Loslassen zurück.
pub const ZURUECK_WEG: i32 = 56;
const BLASE: i32 = 40;

/// Mitte der Blase waagrecht: kommt mit dem Finger herein und bleibt dann
/// stehen.
fn blase_x(weg: i32) -> i32 {
    (weg * 3 / 4).min(ZURUECK_WEG * 3 / 4) - BLASE / 2 + 4
}

/// Runde Blase mit einem Winkel; in der Akzentfarbe, sobald Loslassen gilt.
fn zurueckblase_zeichnen(z: &mut Zeichner<'_>, y: i32, weg: i32) {
    let gilt = weg >= ZURUECK_WEG;
    let f = crate::thema::farben();
    let (x, d) = (blase_x(weg), if gilt { BLASE } else { BLASE - 6 });
    z.schatten(x - d / 2, y - d / 2, d, d, d / 2, 6, 2, if f.dunkel { 10 } else { 5 });
    z.scheibe(x, y, d, if gilt { crate::thema::akzent() } else if f.dunkel { 0x2A3650 } else { 0xFFFFFF });
    let c = if gilt { 0xFFFFFF } else { f.text };
    let (x, y) = (x * 10, y * 10);
    z.strich((x + 28, y - 60), (x - 32, y), 22, c);
    z.strich((x - 32, y), (x + 28, y + 60), 22, c);
}

/// Liegt der Knopf bei (x, y, _, h) im Bild `p` auf hellem Grund?
fn heller_grund(p: &Puffer, (x, y, _, h): (i32, i32, i32, i32)) -> bool {
    let (mx, my) = ((x + 6).clamp(0, p.w as i32 - 1), (y + h / 2).clamp(0, p.h as i32 - 1));
    p.w > 0 && p.h > 0 && crate::dunkel::helligkeit(crate::grafik::von565(p.punkt(mx, my))) > 120
}

/// Ist der Knopf `l` im Bild eine Kapsel? Dann sieht seine Ecke aus wie der
/// Grund daneben und nicht wie seine Mitte. (Eine Listenzeile hat keine eigene
/// Fläche, da ist alles gleich.)
fn kapsel(p: &Puffer, (x, y, w, h): (i32, i32, i32, i32)) -> bool {
    let (d, g) = (h / 9, (p.w as i32 - 1, p.h as i32 - 1));
    if h < 24 || w < h || x + w > g.0 || y + h > g.1 {
        return false;
    }
    let bei = |x: i32, y: i32| crate::grafik::von565(p.punkt(x.max(0), y.max(0)));
    let ecke = bei(x + d, y + d);
    let weit = |c: u32| (0..3).map(|i| ((ecke >> (8 * i) & 255) as i32 - (c >> (8 * i) & 255) as i32).abs()).sum::<i32>();
    weit(bei(x - 2, y + d)) + 12 < weit(bei(x + d, y + h / 2))
}

/// Z81: gedrückten Knopf hervorheben: auf hellem Grund etwas dunkler, auf
/// dunklem heller. Nur, solange es den Knopf noch gibt: Auf der Seite danach
/// läge sonst ein grauer Kasten. Nach dem Loslassen zählt das erst, wenn das
/// Programm fertig gezeichnet hat (`steht`).
fn leuchten_zeichnen(z: &mut Zeichner<'_>, f: &Fenster, l: &Leuchten, steht: bool) {
    let (x, y, w, h) = l.lage;
    let gibt_es = |v: &[Knopf]| v.iter().any(|k| (k.x, k.y, k.w, k.h) == l.lage);
    if (steht || l.los.is_none()) && l.feld.is_none() && !gibt_es(&f.knoepfe) && !gibt_es(&f.knoepfe_vorher) {
        return;
    }
    let c = zu565(if l.hell { 0x000000 } else { 0xFFFFFF });
    // etwa quadratische kleine Knöpfe sind rund (Schliessen, Zurück, Musik)
    let rund = (w - h).abs() <= 4 && h <= 52 && !crate::thema::oldschool();
    let e = match l.feld {
        Some(r) => Ecken::rund(r),
        None if l.kapsel => Ecken::rund((h / 2).min(24)),
        None if rund => Ecken::rund(w.min(h) / 2),
        None => knopf_ecken(h),
    };
    z.rund_mit(f.x + x, f.y + y, w, h, e, l.deckung as u32, &|_| c);
}

/// Z81: Farbwelt eines Fensters: Dienste (Taskleiste, Menü, Sperre) und
/// Programme mit eigenen Farben zeichnen unverändert.
pub fn farbwelt(ebene: i32, eigen: bool) -> Farbwelt {
    if crate::thema::oldschool() {
        if !eigen && ebene == 0 && crate::dunkel::AN.load(std::sync::atomic::Ordering::Relaxed) { Farbwelt::AltDunkel } else { Farbwelt::Echt }
    } else if eigen || ebene != 0 {
        Farbwelt::Echt
    } else if crate::dunkel::AN.load(std::sync::atomic::Ordering::Relaxed) {
        Farbwelt::Dunkel
    } else {
        Farbwelt::Hell
    }
}

/// Ecken eines Knopfs der Höhe `h`.
pub fn knopf_ecken(h: i32) -> Ecken {
    if crate::thema::oldschool() {
        return Ecken::default();
    }
    Ecken::rund(if h >= 24 { (h * 3 / 10).min(12) } else { (h / 5).min(4) })
}

/// Z81: Grund eines älteren Programms: das Glas seines Fensters, weisse
/// Flächen heller hinterlegt. Ohne Desktop oder „deckend“ eine feste Farbe.
pub fn grund_malen(z: &mut Zeichner<'_>, (x, y, w, h): (i32, i32, i32, i32), art: crate::thema::Grundart) {
    let f = crate::thema::farben();
    let hell = art == crate::thema::Grundart::Flaeche;
    match (crate::glas::desktop(), crate::thema::klarheit(&f.fenster)) {
        (Some(k), Some(m)) => {
            let lage = (z.schirm.0 + z.ox, z.schirm.1 + z.oy);
            crate::glas::innen(z, (x, y, w, h), &m, if hell { (0xFFFFFF, if f.dunkel { 12 } else { 110 }) } else { (0, 0) }, &k, lage);
        }
        _ if hell => z.fuellen565(x, y, w, h, zu565(f.flaeche)),
        _ => z.fuellen565(x, y, w, h, zu565(z.grund.filter(|_| crate::thema::oldschool()).unwrap_or(f.grund))),
    }
}

fn heller(c: u32, d: i32) -> u32 {
    let k = |v: u32| (v as i32 + d).clamp(0, 255) as u32;
    k(c >> 16 & 0xFF) << 16 | k(c >> 8 & 0xFF) << 8 | k(c & 0xFF)
}

/// Knopf im Stil „KolibriOS“: Verlauf mit heller und dunkler Kante.
fn knopf_alt(z: &mut Zeichner<'_>, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    z.geraet(|g, l| {
        let (x, y, w, h) = l.kasten(x, y, w, h);
        for k in 0..h {
            let c = heller(farbe, 24 - (k * 40 / h.max(1)));
            g.fuellen565(x, y + k, w, 1, zu565(c));
        }
    });
    z.rahmen((x, y, w, h), 1, heller(farbe, 60), heller(farbe, -70));
}

/// Knopf eines Programms zeichnen; `farbe` wie vom Programm angegeben. Graue
/// Knöpfe sind ein Schleier über dem Glas, weisse eine helle Taste, breite
/// weisse Zeilen (Listen) nur eine Haarlinie; Farben bleiben Farben.
pub fn knopf_zeichnen(z: &mut Zeichner<'_>, x: i32, y: i32, w: i32, h: i32, farbe: u32) {
    use crate::thema::{Grundart, grund_art, umrechnen};
    let farbe = farbe & 0xFF_FFFF;
    if crate::thema::oldschool() {
        let c = umrechnen(farbe, z.welt);
        return knopf_alt(z, x, y, w, h, c);
    }
    let f = crate::thema::farben();
    let e = knopf_ecken(h);
    if z.welt == Farbwelt::Echt {
        z.rund(x, y, w, h, e, farbe);
        return;
    }
    let schleier = |z: &mut Zeichner<'_>, (c, a): (u32, i32)| {
        let c = zu565(c);
        z.rund_mit(x, y, w, h, e, (a / 8).max(1) as u32, &|_| c);
    };
    let grau = |c: u32| {
        let k = [c >> 16 & 255, c >> 8 & 255, c & 255];
        k.iter().max().unwrap_or(&0) - k.iter().min().unwrap_or(&0) <= 24
    };
    match grund_art(farbe, z.welt) {
        Grundart::Grund | Grundart::Flaeche => {
            grund_malen(z, (x, y, w, h), Grundart::Grund);
            if w > 240 && h <= 64 {
                let (c, a) = f.linie;
                z.haarschleier(x, y + h - 1, w, 1, c, (a / 8) as u32);
            } else {
                schleier(z, f.perle);
            }
        }
        Grundart::Farbe if grau(farbe) && crate::dunkel::helligkeit(farbe) > 150 => {
            grund_malen(z, (x, y, w, h), Grundart::Grund);
            schleier(z, (f.fuellung.0, f.fuellung.1 * 5 / 4));
        }
        Grundart::Farbe => {
            grund_malen(z, (x, y, w, h), Grundart::Grund);
            z.rund(x, y, w, h, e, umrechnen(farbe, z.welt));
        }
    }
}

/// Bitmap an (x, 0) in den Zeichner kopieren.
fn bitmap(z: &mut Zeichner<'_>, b: &crate::skin::Bild, x: i32, fach: i32) {
    z.punktbild(x, 0, (b.w, b.h), fach, &mut |j, i, aus| {
        let Some(zeile) = b.px.get((j * b.w + i) as usize..) else { return false };
        aus.iter_mut().zip(zeile).for_each(|(p, &c)| *p = u32::from(zu565(c)));
        true
    });
}

/// Titelleiste, dann Rand links, rechts, unten – so breit, dass die
/// Lichtkante des Glases ganz darin liegt.
fn rahmen_teile(w: i32, h: i32, hoehe: i32) -> [(i32, i32, i32, i32); 4] {
    [(0, 0, w, hoehe), (0, hoehe, RAHMEN, h - hoehe), (w - RAHMEN, hoehe, RAHMEN, h - hoehe), (0, h - RAHMEN, w, RAHMEN)]
}

fn rahmen_material(m: &crate::glas::Material, aktiv: bool) -> crate::glas::Material {
    if aktiv { *m } else { crate::glas::Material { deckung: m.deckung - m.deckung / 8, ..*m } }
}

/// Z95: Glasfläche `l` (Lage im Arbeitsbereich eines solchen Fensters) mit
/// Eckradius `r` aus dem Material `m` vorrechnen, etwa eine Seitenleiste.
pub fn flaeche_vorrechnen(l: (i32, i32, i32, i32), r: i32, m: &crate::glas::Material) {
    let Some((k, m)) = crate::glas::desktop().zip(crate::thema::klarheit(m)) else { return };
    let (x, y) = crate::prozess::kern_abschnitt(|| mit_welt(|w| (w.arbeitsflaeche.0 + RAHMEN, w.arbeitsflaeche.1 + w.skin.hoehe)));
    crate::glas::stueck_bereiten((x, y), l, Ecken::rund(r), &m, &k, (0, 0, l.2, l.3));
}

/// Z95: Rahmen eines Fensters, das die Arbeitsfläche füllt (die meisten
/// Programme), in Ruhe vorrechnen – am Board 60 ms, die sonst das Öffnen
/// aufhalten. `i`-ter Teil (erst aktiv, dann inaktiv); false: alle da.
pub fn rahmen_vorrechnen(i: usize) -> bool {
    let farben = crate::thema::farben();
    let Some((k, m)) = crate::glas::desktop().zip(crate::thema::klarheit(&farben.fenster)) else { return false };
    let (x, y, w, h, hoehe) = crate::prozess::kern_abschnitt(|| {
        mit_welt(|w| {
            let (l, o, r, u) = w.arbeitsflaeche;
            (l, o, r - l + 1, u - o + 1, w.skin.hoehe)
        })
    });
    let Some(&(tx, ty, tw, th)) = rahmen_teile(w, h, hoehe).get(i % 4).filter(|_| i < 8) else { return false };
    let l = LUFT;
    crate::glas::stueck_bereiten((x, y), (l, l, w - 2 * l, h - 2 * l), Ecken::rund(ECKE_BREIT), &rahmen_material(&m, i < 4), &k, (tx - l, ty - l, tw, th));
    true
}

/// Z81: Glas des Rahmens: Titelleiste und Ränder als Teile einer einzigen
/// Fläche in der Grösse des Fensters (`kopf`: nur die Titelleiste).
fn rahmen_glas(f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool, nur_kopf: bool) {
    let mut z = Zeichner::neu(p);
    let ganz = z.clip;
    let teile = rahmen_teile(f.w, f.h, skin.hoehe.min(f.h));
    // Kopf und Rahmen werden stets nacheinander gerufen (`rahmen_zeichnen`,
    // `kopf_zeichnen`): jeder nur sein Teil
    for &(x, y, b, t) in if nur_kopf { &teile[..1] } else { &teile[1..] } {
        z.clip = ganz.schnitt(Clip { x0: x, y0: y, x1: x + b, y1: y + t });
        rahmen_teil(&mut z, f, aktiv, (x, y, b, t));
    }
}

/// Glas des Rahmens im Rechteck (x, y, b, t) des Fensters; (0, 0) von `z` ist
/// seine Ecke.
pub(crate) fn rahmen_teil(z: &mut Zeichner<'_>, f: &Fenster, aktiv: bool, (x, y, b, t): (i32, i32, i32, i32)) {
    let farben = crate::thema::farben();
    let (l, ecken) = (f.umriss_rahmen.luft, f.umriss_rahmen.ecken);
    match crate::glas::desktop().zip(crate::thema::klarheit(&farben.fenster)) {
        Some((k, m)) => {
            let m = rahmen_material(&m, aktiv);
            // (Z95: jeder Teil für sich gemerkt)
            crate::glas::flaeche_teil(z, (l, l, f.w - 2 * l, f.h - 2 * l), ecken, &m, &k, (f.x, f.y), (x - l, y - l, b, t));
        }
        None => z.fuellen565(x, y, b, t, zu565(farben.grund)),
    }
}

/// Unter der Titelleiste bleibt vom gewölbten Rand nur der schmale Rahmen:
/// Links und rechts läuft die Wölbung deshalb nach unten aus, statt an der
/// Unterkante der Leiste mit einer Stufe zu enden.
fn kopf_auslauf(f: &Fenster, p: &mut Puffer, hoehe: i32, aktiv: bool) {
    const LANG: i32 = 16;
    let Some((k, m)) = crate::glas::desktop().zip(crate::thema::klarheit(&crate::thema::farben().fenster)) else { return };
    let m = rahmen_material(&m, aktiv);
    let (breit, y) = (m.rand + 2, hoehe - LANG);
    if y < ECKE_BREIT || f.w < 4 * breit {
        return;
    }
    let mut glatt = Puffer::im_mass(breit as usize, LANG as usize, 0, p.mass);
    let (m2, gb, gh, pw) = (p.mass, glatt.gw(), glatt.gh(), p.gw());
    for x in [RAHMEN, f.w - RAHMEN - breit] {
        crate::glas::innen(&mut Zeichner::neu(&mut glatt), (0, 0, breit, LANG), &m, (0, 0), &k, (f.x + x, f.y + y));
        let (x, y) = (m2.kante(x) as usize, m2.kante(y) as usize);
        for (j, reihe) in glatt.px.chunks_exact(gb).enumerate() {
            let ziel = (y + j) * pw + x;
            let Some(ziel) = p.px.get_mut(ziel..ziel + gb) else { return };
            for (a, b) in ziel.iter_mut().zip(reihe) {
                *a = crate::grafik::mischen565(*a, *b, (j as u32 + 1) * 32 / gh as u32);
            }
        }
    }
}

/// Z81: Titelleiste: Titel links, rechts zwei schwebende runde Knöpfe.
fn kopf_modern(f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool) {
    let farben = crate::thema::farben();
    rahmen_glas(f, p, skin, aktiv, true);
    kopf_auslauf(f, p, skin.hoehe.min(f.h), aktiv);
    let (w, hoehe) = (f.w, skin.hoehe);
    let text = if aktiv { farben.text } else { farben.text2 };
    let mut z = Zeichner::neu(p);
    z.clip = Clip { x0: 0, y0: 0, x1: w, y1: hoehe.min(z.p.h as i32) };
    if f.flags & 1 != 0 && !f.titel.is_empty() {
        use crate::glatt::{Stil, breite, grundlinie, versal, zeichnen_gekuerzt};
        // über die ganze Breite steht er in jedem Programm gleich: über dem
        // Anfang des Inhalts
        let x = if f.umriss_rahmen.luft > 0 { 25 } else { 20 };
        let platz = (w + if f.zugehoerig { skin.knopf_zu.0 } else { skin.knopf_min.0 } - 4 - x).max(16);
        // schmale Fenster: kleinere Schrift statt eines kurzen Rests
        let stil = if breite(Stil::Titel, &f.titel) <= platz { Stil::Titel } else { Stil::TextFett };
        let y = hoehe / 2 - grundlinie(stil) + versal(stil) / 2;
        zeichnen_gekuerzt(&mut z, stil, x, y, &f.titel, text, platz);
    }
    for ((kx, ky, kw, kh), zu) in [(skin.knopf_min, false), (skin.knopf_zu, true)] {
        if !zu && f.zugehoerig {
            continue;
        }
        let (mx, my) = (w + kx + kw / 2, ky + kh / 2);
        if aktiv && !farben.dunkel && crate::glas::desktop().zip(crate::thema::klarheit(&farben.fenster)).is_none() {
            // auf hellem, festem Grund ginge Weiss unter: feine Kante
            z.rund_rand(mx - 16, my - 16, 32, 32, Ecken::rund(16), farben.flaeche, crate::thema::misch(farben.grund, farben.text, 34));
        } else if aktiv {
            let (c, a) = farben.perle;
            let c = zu565(c);
            z.rund_mit(mx - 16, my - 16, 32, 32, Ecken::rund(16), (a / 8) as u32, &|_| c);
        }
        let (mx, my) = (mx * 10, my * 10);
        if zu {
            z.strich((mx - 42, my - 42), (mx + 42, my + 42), 17, text);
            z.strich((mx + 42, my - 42), (mx - 42, my + 42), 17, text);
        } else {
            z.strich((mx - 50, my), (mx + 50, my), 17, text);
        }
    }
}

/// Kopf eines Skin-Fensters (Stil 3/4) inkl. Titel – wie
/// `drawwindow_IV_caption` (links-Bitmap, Basis gekachelt, oper rechts) und
/// `window._.draw_window_caption` (Titel 8×16 in Farbe `grab_text`).
fn kopf_auf(z: &mut Zeichner<'_>, w: i32, h: i32, titel: &str, flags: u32, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let hoehe = skin.hoehe;
    let mit_titel = flags & 1 != 0;
    let clip = z.clip;
    z.clip = clip.schnitt(Clip { x0: z.ox, y0: z.oy, x1: z.ox + w, y1: z.oy + hoehe.min(h) });
    match &skin.bilder {
        Some(b) => {
            let [links, oper, basis] = if aktiv { &b.aktiv } else { &b.inaktiv };
            let s = skin.skala.max(1);
            bitmap(z, links, 0, s);
            let ende = w - oper.w * s;
            let mut x = links.w * s;
            while basis.w > 0 && x < ende {
                bitmap(z, basis, x, s);
                x += basis.w * s;
            }
            bitmap(z, oper, ende, s);
        }
        None => {
            let c = if aktiv { skin.kopf_aktiv } else { skin.kopf_inaktiv };
            for k in 0..hoehe {
                z.fuellen565(0, k, w, 1, zu565(heller(c, 20 - k * 30 / hoehe.max(1))));
            }
            let aussen = if aktiv { skin.rahmen_aktiv.1 } else { skin.rahmen_inaktiv.1 };
            // unten offen: Der Rahmen geht im Fenster weiter
            z.rahmen((0, 0, w, hoehe + 9), 1, aussen, aussen);
            for (b, zeichen) in [(skin.knopf_zu, b'x'), (skin.knopf_min, b'_')] {
                let bx = if b.0 < 0 { w + b.0 } else { b.0 };
                knopf_alt(z, bx, b.1, b.2, b.3, if zeichen == b'x' { 0xB03030 } else { c });
                let gl = [u32::from(zeichen)];
                let cx = bx + (b.2 - 6) / 2;
                let cy = b.1 + (b.3 - 9) / 2 - if zeichen == b'x' { 1 } else { 2 };
                let farbe = zu565(0xFFFFFF);
                schrift::punkte_zeichnen(&mut *z, &gl, Kodierung::Cp866Klein, 1, cx, cy, farbe);
            }
        }
    }
    let (l, o, r, u) = skin.raender;
    if mit_titel && !titel.is_empty() && w - l - r > 0 {
        let zeichen = schrift::zeichen(titel.as_bytes(), Kodierung::Utf8, false, usize::MAX);
        let n = ((w - l - r) / 8) as usize;
        let farbe = zu565(titel_farbe);
        let ty = (hoehe - u - o) / 2 + o - 8;
        schrift::punkte_zeichnen(&mut *z, &zeichen[..zeichen.len().min(n)], Kodierung::Utf8, 1, l, ty, farbe);
    }
    z.clip = clip;
}

pub fn kopf_zeichnen(f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    if skin.modern {
        kopf_modern(f, p, skin, aktiv);
        return;
    }
    let (w, hoehe) = (f.w, skin.hoehe);
    let mut z = Zeichner::neu(p);
    z.clip = Clip { x0: 0, y0: 0, x1: w, y1: hoehe.min(z.p.h as i32) };
    kopf_auf(&mut z, w, f.h, &f.titel, f.flags, skin, aktiv, titel_farbe);
}

/// Rahmen eines Skin-Fensters unterhalb des Kopfes: aussen 1, rahmen 3,
/// innen 1 Pixel (`drawwindow_IV`).
pub fn rahmen_zeichnen(f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool) {
    let (w, h, k) = (f.w, f.h, skin.hoehe);
    if skin.modern {
        rahmen_glas(f, p, skin, aktiv, false);
        return;
    }
    let (innen, aussen, rahmen) = if aktiv { skin.rahmen_aktiv } else { skin.rahmen_inaktiv };
    // die feinen Linien aussen und innen sind auf allen Seiten gleich dick
    Zeichner::neu(p).geraet(|g, l| {
        let ((_, _, w, h), oben, d) = (l.kasten(0, 0, w, h), l.y(k - 1), l.l(1));
        let breit = l.x(5);
        for (i, dick, c) in [(0, d, aussen), (d, breit - 2 * d, rahmen), (breit - d, d, innen)] {
            let c = zu565(c);
            let oben = oben.max(i);
            g.fuellen565(i, h - i - dick, w - 2 * i, dick, c);
            g.fuellen565(i, oben, dick, h - i - oben, c);
            g.fuellen565(w - i - dick, oben, dick, h - i - oben, c);
        }
    });
}

/// So viele Spalten und Zeilen am Rand eines neuen Fensters lässt
/// [`fenster_zeichnen`] (teils) frei; alles andere überzeichnet es. None:
/// mehr als das.
pub(crate) fn rand_offen(skin: &Skin, stil: u32, flags: u32, (w, h): (i32, i32)) -> Option<(i32, i32)> {
    let voll = skin.modern && matches!(stil, 3 | 4) && flags & 4 == 0 && w > 4 * RAHMEN && h >= skin.hoehe + 26;
    voll.then_some((LUFT + 1, LUFT + ECKE_FREI.max(ECKE_BREIT)))
}

/// Die Zeilen `von` bis `bis` des Inneren (Fenster mit Skin) mit seinem Grund
/// füllen, samt Innenrand: Dort malt sonst niemand. false: Danach kommt nichts
/// mehr.
pub(crate) fn inneres_fuellen(f: &Fenster, p: &mut Puffer, skin: &Skin, (von, bis): (i32, i32)) -> bool {
    let (x, y, w, h) = f.inneres(skin);
    let n = bis.min(h) - von;
    if f.flags & 4 != 0 || f.h < 26 || n <= 0 {
        return false;
    }
    let mut z = Zeichner::neu(p);
    z.schirm = (f.x, f.y);
    if f.grund == crate::thema::Grundart::Farbe {
        z.rechteck(x, y + von, w, n, f.arbeit);
    } else {
        grund_malen(&mut z, (x, y + von, w, n), f.grund);
    }
    bis < h
}

fn rahmen_auf(z: &mut Zeichner<'_>, w: i32, h: i32, k: i32, innen: u32, aussen: u32, rahmen: u32) {
    for (i, c) in [(0, aussen), (1, rahmen), (2, rahmen), (3, rahmen), (4, innen)] {
        let c = zu565(c);
        let oben = (k - 1).max(i);
        z.fuellen565(i, h - 1 - i, w - 2 * i, 1, c);
        z.fuellen565(i, oben, 1, h - i - oben, c);
        z.fuellen565(w - 1 - i, oben, 1, h - i - oben, c);
    }
}

struct FensterDekor<'a> {
    w: i32,
    h: i32,
    stil: u32,
    flags: u32,
    arbeit: u32,
    kopf: u32,
    titel: &'a str,
    arbeitsbereich: (i32, i32, i32, i32),
}

fn fenster_auf(z: &mut Zeichner<'_>, f: &FensterDekor<'_>, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let (w, h) = (f.w, f.h);
    let (ax, ay, aw, ah) = f.arbeitsbereich;
    let fuellen = f.flags & 4 == 0;
    match f.stil {
        3 | 4 => {
            let (innen, aussen, rahmen) = if aktiv { skin.rahmen_aktiv } else { skin.rahmen_inaktiv };
            rahmen_auf(z, w, h, skin.hoehe, innen, aussen, rahmen);
            kopf_auf(z, w, h, f.titel, f.flags, skin, aktiv, titel_farbe);
            if fuellen && h >= 26 {
                z.rechteck(ax, ay, aw, ah, f.arbeit);
            }
        }
        0 | 2 => {
            let kopf = f.kopf & 0xFF_FFFF;
            if fuellen {
                z.rechteck(0, 0, w, h, f.arbeit);
            }
            if f.flags & 1 != 0 {
                z.fuellen565(0, 0, w, 21, zu565(kopf));
            }
            let c = zu565(heller(kopf, -60));
            z.fuellen565(0, 0, w, 1, c);
            z.fuellen565(0, h - 1, w, 1, c);
            z.fuellen565(0, 0, 1, h, c);
            z.fuellen565(w - 1, 0, 1, h, c);
        }
        _ => {}
    }
}

/// Ganzes Fenster `f` nach Funktion 0 in sein Bild `p` zeichnen (Rahmen,
/// Kopf, Arbeitsbereich).
pub fn fenster_zeichnen(f: &Fenster, p: &mut Puffer, skin: &Skin, aktiv: bool, titel_farbe: u32) {
    let (w, h) = (f.w, f.h);
    let fuellen = f.flags & 4 == 0;
    let arbeit = f.arbeit;
    match f.stil {
        3 | 4 => {
            rahmen_zeichnen(f, p, skin, aktiv);
            kopf_zeichnen(f, p, skin, aktiv, titel_farbe);
            inneres_fuellen(f, p, skin, (0, h));
        }
        0 | 2 => {
            let kopf = f.kopf & 0xFF_FFFF;
            let mut z = Zeichner::neu(p);
            if fuellen {
                z.rechteck(0, 0, w, h, arbeit);
            }
            if f.flags & 1 != 0 {
                z.fuellen565(0, 0, w, 21, zu565(kopf));
            }
            z.kasten(0, 0, w, h, 1, heller(kopf, -60), None);

        }
        _ => {}
    }
}

#[cfg(test)]
mod direkt_tests {
    use super::*;

    #[test]
    fn direktarbeit_wartet_vor_dem_ersten_fenster_auf_einen_zeichner() {
        let mut welt = Welt::neu(640, 360);
        welt.direkt_redraw_einschalten(0);
        assert!(!welt.direkt_arbeit_offen(false));
        assert!(welt.direkt_arbeit_offen(true));
        welt.direkt_ziel_benoetigt = true;
        assert!(welt.direkt_arbeit_offen(false));
    }

    #[test]
    fn redraw_wartet_hoechstens_hundert_millisekunden_und_warnt_einmal() {
        let mut r = DirektRedraw::default();
        assert_eq!(r.beenden(), DirektRedrawEnde::NichtBegonnen);
        r.anfordern(10);
        assert_eq!(r.stand(10 + NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        assert_eq!(r.stand(10 + NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: true });
        assert_eq!(r.stand(11 + NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: false });
        r.beginnen(12 + NEUZEICHNEN_HALTEN_NS, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.stand(u64::MAX), DirektRedrawStand::Fertig);
    }

    #[test]
    fn neue_anforderung_waehrend_redraw_bleibt_nach_altem_ende_offen() {
        let mut r = DirektRedraw::default();
        r.anfordern(0);
        r.beginnen(1, true).unwrap();
        r.anfordern(20);
        r.beginnen(21, false).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.beenden(), DirektRedrawEnde::Erneut);
        assert_eq!(r.stand(20 + NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        r.beginnen(30, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.stand(30), DirektRedrawStand::Fertig);
    }

    #[test]
    fn teilweises_redraw_erfuellt_keine_vollstaendige_anforderung() {
        let mut r = DirektRedraw::default();
        r.anfordern(0);
        r.beginnen(1, false).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(2), DirektRedrawStand::Warten);
        r.beginnen(3, false).unwrap();
        r.beginnen(4, true).unwrap();
        assert_eq!(r.beenden(), DirektRedrawEnde::Fertig);
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(5), DirektRedrawStand::Fertig);
    }

    #[test]
    fn fortlaufende_teilredraws_blockieren_nicht_unbegrenzt() {
        let mut r = DirektRedraw::default();
        r.beginnen(0, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS - 1), DirektRedrawStand::Warten);
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        r.beginnen(NEUZEICHNEN_HALTEN_NS, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS), DirektRedrawStand::Abgelaufen { warnen: true });
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 1), DirektRedrawStand::Abgelaufen { warnen: false });
        assert_eq!(r.beenden(), DirektRedrawEnde::InArbeit);
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 2), DirektRedrawStand::Fertig);
        r.beginnen(NEUZEICHNEN_HALTEN_NS + 3, false).unwrap();
        assert_eq!(r.stand(NEUZEICHNEN_HALTEN_NS + 3), DirektRedrawStand::Warten);
    }

    #[test]
    fn fensterdekoration_bleibt_wie_der_gepufferte_weg() {
        let skin = Skin::default();
        let mut f = Fenster {
            x: 0, y: 0, w: 40, h: 36, stil: 0, flags: 0, arbeit: 0xabcdef, kopf: 0x123456,
            titel: "Test".into(), buf: Puffer::neu(40, 36, 0), knoepfe: Vec::new(), knoepfe_vorher: Vec::new(),
            minimiert: false, vor_max: None, immer_oben: false, unbeweglich: false, ebene: 0,
            zeiger: 0, zeichenflaeche: None, versatz: 0,
        };
        for stil in [0, 1, 2, 3, 4] {
            for flags in [0, 1, 4] {
                for aktiv in [false, true] {
                    f.stil = stil;
                    f.flags = flags;
                    f.buf.px.fill(0x1234);
                    fenster_zeichnen(&mut f, &skin, aktiv, 0xffffff);
                    let ist = f.buf.px.clone();
                    f.buf.px.fill(0x1234);
                    let (w, h) = (f.w, f.h);
                    let (ax, ay, aw, ah) = f.arbeitsbereich(&skin);
                    match stil {
                        3 | 4 => {
                            rahmen_zeichnen(&mut f, &skin, aktiv);
                            kopf_zeichnen(&mut f, &skin, aktiv, 0xffffff);
                            if flags & 4 == 0 && h >= 26 {
                                Zeichner::neu(&mut f.buf).rechteck(ax, ay, aw, ah, f.arbeit);
                            }
                        }
                        0 | 2 => {
                            let mut z = Zeichner::neu(&mut f.buf);
                            if flags & 4 == 0 { z.rechteck(0, 0, w, h, f.arbeit); }
                            if flags & 1 != 0 { z.fuellen565(0, 0, w, 21, zu565(f.kopf)); }
                            let c = zu565(heller(f.kopf, -60));
                            z.fuellen565(0, 0, w, 1, c);
                            z.fuellen565(0, h - 1, w, 1, c);
                            z.fuellen565(0, 0, 1, h, c);
                            z.fuellen565(w - 1, 0, 1, h, c);
                        }
                        _ => {}
                    }
                    assert_eq!(ist, f.buf.px, "stil={stil}, flags={flags}, aktiv={aktiv}");
                }
            }
        }
    }

    #[test]
    fn ganzes_fenster_auf_gedrehter_flaeche() {
        let skin = Skin::default();
        let (w, h) = (24, 28);
        for stil in [0, 1, 2, 3, 4] {
            for flags in [0, 1, 4] {
                for aktiv in [false, true] {
                    let daten = FensterDekor {
                        w, h, stil, flags, arbeit: 0x123456, kopf: 0xabcdef, titel: "Test",
                        arbeitsbereich: (5, skin.hoehe, w - 10, h - skin.hoehe - 5),
                    };
                    let mut referenz = Puffer::neu(w as usize, h as usize, 0x654321);
                    fenster_auf(&mut Zeichner::neu(&mut referenz), &daten, &skin, aktiv, 0xffffff);
                    for flip in [false, true] {
                        let mut px = vec![zu565(0x654321); (w * h) as usize];
                        let mut z = Zeichner::neu_gedreht(&mut px, w as usize, h as usize, flip).unwrap();
                        fenster_auf(&mut z, &daten, &skin, aktiv, 0xffffff);
                        for y in 0..h as usize {
                            for x in 0..w as usize {
                                let index = if flip { x * h as usize + h as usize - 1 - y } else { (w as usize - 1 - x) * h as usize + y };
                                assert_eq!(z.p.px[index], referenz.px[y * w as usize + x], "stil={stil}, flags={flags}, aktiv={aktiv}, flip={flip}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fensterdekoration_beachtet_versatz_und_ueberdeckung() {
        let skin = Skin::default();
        let (w, h) = (24, 28);
        let mut referenz = Puffer::neu(w, h, 0x123456);
        let mut z = Zeichner::neu(&mut referenz);
        kopf_auf(&mut z, w as i32, h as i32, "Titel", 1, &skin, true, 0xffffff);
        let (innen, aussen, rahmen) = skin.rahmen_aktiv;
        rahmen_auf(&mut z, w as i32, h as i32, skin.hoehe, innen, aussen, rahmen);

        let (sw, sh) = (32, 34);
        let sichtbar = Clip { x0: 7, y0: 4, x1: 20, y1: 30 };
        let leer = zu565(0x123456);
        for flip in [false, true] {
            let mut px = vec![leer; sw * sh];
            let mut z = Zeichner::neu_gedreht(&mut px, sw, sh, flip).unwrap();
            z.ox = 3;
            z.oy = 2;
            z.clip = sichtbar;
            kopf_auf(&mut z, w as i32, h as i32, "Titel", 1, &skin, true, 0xffffff);
            assert_eq!(z.clip, sichtbar);
            rahmen_auf(&mut z, w as i32, h as i32, skin.hoehe, innen, aussen, rahmen);
            for y in 0..sh {
                for x in 0..sw {
                    let erwartet = if x >= sichtbar.x0 as usize && x < sichtbar.x1 as usize
                        && y >= sichtbar.y0 as usize && y < sichtbar.y1 as usize
                        && x >= 3 && x < 3 + w && y >= 2 && y < 2 + h
                    {
                        referenz.px[(y - 2) * w + x - 3]
                    } else {
                        leer
                    };
                    let index = if flip { x * sh + sh - 1 - y } else { (sw - 1 - x) * sh + y };
                    assert_eq!(z.p.px[index], erwartet, "flip={flip}, x={x}, y={y}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// K362: Die Bildausgabe lässt andere nicht nach jedem langen Bild vor,
    /// sondern erst, wenn jemand lange wartet oder ein Bild ausfiel.
    #[test]
    fn vor_geht_wer_lange_wartet() {
        let seit = core::sync::atomic::AtomicU32::new(0);
        let v = |t, wartet, ausgefallen| vortreten(&seit, t, wartet, ausgefallen);
        assert!((0..6).all(|i| !v(1000 + 16 * i, true, false)), "eine kurze Bewegung bleibt am Stück");
        assert!(v(1101, true, false), "nach 100 ms");
        assert!(!v(1120, true, false), "danach wartet er neu");
        assert!(v(1136, true, true), "ein Bild fiel aus: gleich");
        assert!(!v(1150, false, true), "es wartet niemand");
        assert!(!v(1160, true, false) && !v(1200, false, false) && !v(1290, true, false), "dazwischen war er dran");
    }

    /// Runde Ecken nur am Rand der Rundung gerechnet: dasselbe wie Punkt für
    /// Punkt, auch wenn sich die Ecken berühren und im Ausschnitt.
    #[test]
    fn ecken_wie_punkt_fuer_punkt() {
        for (w, h, e) in [(60, 40, Ecken::rund(16)), (33, 50, Ecken { ol: 12, or: 5, ur: 0, ul: 20 }), (24, 24, Ecken::rund(12)), (15, 40, Ecken { ol: 14, or: 14, ur: 2, ul: 14 })] {
            let mut bild = Puffer::neu(w, h, 0);
            bild.px.iter_mut().enumerate().for_each(|(i, p)| *p = (i as u32).wrapping_mul(40_503) as u16);
            let innen = Clip { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
            for a in [32, 13] {
                for clip in [Clip { x0: 0, y0: 0, x1: 80, y1: 70 }, Clip { x0: 14, y0: 9, x1: 31, y1: 44 }] {
                    let grund = Puffer::neu(80, 70, 0x8040C0);
                    let mut ist = grund.clone();
                    let mut z = Zeichner::neu(&mut ist);
                    z.clip = clip;
                    fenster_zeilen(&mut z, Quelle::Bild(&bild), (7, 5), innen, innen, e, Deckung::Gleich(a as i32), None, true);
                    let mut soll = grund;
                    for y in 0..h as i32 {
                        for x in 0..w as i32 {
                            let (dy, dx) = (y.min(h as i32 - 1 - y), x.min(w as i32 - 1 - x));
                            let links = x < w as i32 / 2;
                            let r = if y < h as i32 / 2 { if links { e.ol } else { e.or } } else if links { e.ul } else { e.ur };
                            if (clip.x0..clip.x1).contains(&(x + 7)) && (clip.y0..clip.y1).contains(&(y + 5)) {
                                let p = &mut soll.px[((y + 5) * 80 + x + 7) as usize];
                                *p = crate::grafik::mischen565(*p, bild.px[(y * w as i32 + x) as usize], a * crate::grafik::eckendeckung(dx, dy, r) / 32);
                            }
                        }
                    }
                    let anders = ist.px.iter().zip(&soll.px).filter(|(a, b)| a != b).count();
                    assert_eq!(anders, 0, "{w}x{h} {e:?} Deckung {a} in {clip:?}");
                }
            }
        }
    }
}
