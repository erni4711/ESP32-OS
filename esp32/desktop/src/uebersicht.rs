//! App-Übersicht (`@uebersicht`, Z86): Von der Taskleiste nach oben wischen
//! (oder „+N“) zeigt alle offenen Fenster als Karten nebeneinander. Antippen
//! holt ein Fenster nach vorn, nach oben wegwischen oder das Kreuz schliesst
//! es. Die Fenster fahren aus ihrer Lage auf dem Bildschirm in die Karten und
//! zurück; solange der Finger wischt, hängen sie an ihm. Wen ein Fenster davor
//! verdeckt, der erscheint an seinem Platz: Mehrere grosse Fenster zugleich
//! verkleinert die Anzeige nicht in einem Bild. Nicht im Stil „KolibriOS“.

use crate::shell::{LEISTE_H, bildschirm};
use crate::ui::{self, Lage, Schrift, Zeichen, Zug, Zugbild};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use kern::grafik::Zeichner;
use kern::sprache::t;
use kern::sys;
use kern::glas::Material;
use kern::thema::Farben;
use kern::vorschau::{self, Bild};
use kolibri::dekoder::Rgba;

/// So viele Fenster zeigt die Übersicht (mehr offene: die ersten).
pub const HOECHSTENS: usize = 15;
/// Streifen für den Titel unter jeder Karte.
const TITEL_H: i32 = 26;
/// Karten von … bis (y), darunter die Taste „Alle schliessen“.
const OBEN: i32 = 12;
const UNTEN: i32 = 262;
const ALLE: Lage = (320 - 92, 269, 184, 36);
/// ... samt Schatten
const ALLE_PLATZ: Lage = (ALLE.0 - 12, ALLE.1 - 8, ALLE.2 + 24, ALLE.3 + 22);
/// Trefferfläche des Kreuzes an der Ecke rechts oben.
const KREUZ: i32 = 40;
const RUND: i32 = 12;
/// Ab diesem Weg nach oben schliesst das Loslassen, und nach diesem schon,
/// wenn der Finger dabei schnell ist (Punkte je ms).
const WEG: i32 = 48;
const WURF: (i32, f32) = (16, 0.45);
/// Eine Karte unter dem Finger gibt nach: Sie wird in dieser Zeit (ms) an
/// jeder Seite um einen Teil ihrer Grösse kleiner.
const DRUCK_MS: u64 = 90;
const KLEINER: f32 = 40.0;
/// So weit und so lange (ms) fliegt eine Karte, die geht.
const FLUG: (i32, u64) = (90, 120);
/// So lange (ms) braucht eine losgelassene Karte an ihren Platz zurück.
const ZURUECK_MS: u64 = 140;
/// So lange (ms) rücken die Karten zusammen, und so lange fahren sie als
/// Fenster an ihren Platz.
const RUECKEN_MS: u64 = 180;
const HEIM_MS: u64 = 200;
/// So lange (ms) erscheint eine Karte, die auf ihr verkleinertes Bild gewartet
/// hat, und um so viel (an jeder Seite) wächst sie dabei.
const DA_MS: u64 = 120;
const WACHSEN: f32 = 0.06;
/// So viele Zeilen einer Karte malt es am Stück ins Fenster. Währenddessen
/// steht die Anzeige, und danach schaut es nach dem Finger.
const STUECK: i32 = 36;
/// So weit über der Taskleiste ist der Finger, wenn alle Karten liegen.
const HUB: i32 = 150;

/// Karten zuletzt (für Tests und den Autopiloten): x << 16 | y der Mitte.
static MITTEN: [AtomicU32; HOECHSTENS] = [const { AtomicU32::new(0) }; HOECHSTENS];

/// Mitte der Karte `i` auf dem Bildschirm; None, wenn es sie nicht gibt.
pub fn karte_mitte(i: usize) -> Option<(i32, i32)> {
    let v = MITTEN.get(i)?.load(Relaxed);
    (v != 0).then_some(((v >> 16) as i32, (v & 0xFFFF) as i32))
}

/// Kanten (links, oben, rechts, unten) in Gerätepunkten.
type Ort = [f32; 4];

fn kanten((x, y, w, h): Lage) -> Ort {
    let mass = kern::mass::display();
    [x, y, x + w, y + h].map(|k| mass.kante(k) as f32)
}

/// Was von einer Karte schon im Fenster selbst steht. Was fehlt, setzt der
/// Compositor darüber ([`vorschau::stellen`]).
#[derive(Clone, Copy, PartialEq)]
enum Steht {
    Nichts,
    /// Der Finger hat sie herausgenommen, der Titel wartet auf sie
    Titel,
    /// Schatten, Titel und so viele Zeilen des Bilds; die Karte liegt darüber
    Zeilen(i32),
    Alles,
}

struct Karte {
    slot: usize,
    titel: String,
    symbol: Rgba,
    aktiv: bool,
    /// Lage auf dem Bildschirm; minimiert: am Eintrag der Taskleiste
    fenster: Lage,
    minimiert: bool,
    /// Lage in der Übersicht
    ziel: Lage,
    fahrt: Fahrt,
    griff: Griff,
    /// Losgelassen: so hielt sie der Finger, und seit wann. Sie gleitet zurück
    /// oder (`true`) fliegt davon.
    los: Option<(Griff, u64, bool)>,
    /// Davongeflogen; ihr Programm schliesst gerade
    fort: bool,
    steht: Steht,
    /// Ihr Fenster liegt hinter einem anderen
    verdeckt: bool,
    /// Ihr verkleinertes Bild liegt bereit ([`Uebersicht::bilder`])
    bild: bool,
    /// Seit wann (ns) es sie zu sehen gibt; None: Sie wartet auf ihr Bild
    da: Option<u64>,
}

impl Karte {
    /// Der Finger hat nichts mit ihr zu tun.
    fn ruht(&self) -> bool {
        self.griff == Griff::default() && self.los.is_none()
    }

    /// Wo sie zur Zeit `t` ist und wie deckend (0–1).
    fn bei(&self, t: u64) -> (Ort, f32) {
        let (ort, deckung) = self.fahrt.bei(t);
        let g = match self.los {
            None => self.griff,
            Some((g, seit, true)) => g.nach(Griff { weg: g.weg + FLUG.0 as f32, druck: 1.0 }, anteil(t, seit, FLUG.1)),
            Some((g, seit, false)) => g.nach(Griff::default(), sanft(anteil(t, seit, ZURUECK_MS))),
        };
        let fliegt = self.los.filter(|l| l.2).map_or(1.0, |l| 1.0 - anteil(t, l.1, FLUG.1));
        // (je weiter oben, desto durchsichtiger)
        (g.ort(ort), deckung * fliegt * (1.0 - g.weg / 160.0).max(0.2) * self.da(t))
    }

    /// Wie weit sie schon erschienen ist (0–1).
    fn da(&self, t: u64) -> f32 {
        self.da.map_or(0.0, |seit| anteil(t, seit, DA_MS))
    }

    /// Fährt sie als Fenster los und kommt so zurück? Sonst erscheint und
    /// vergeht sie an ihrem Platz.
    fn als_fenster(&self) -> bool {
        !self.verdeckt || self.minimiert
    }

    /// Lage und Deckung in der Übersicht, solange sie noch nicht da ist.
    fn klein(&self) -> (Ort, f32) {
        let [x0, y0, x1, y1] = kanten(self.ziel);
        let (b, h) = ((x1 - x0) * WACHSEN, (y1 - y0) * WACHSEN);
        ([x0 + b, y0 + h, x1 - b, y1 - h], 0.0)
    }

    /// Lage und Deckung, wenn die Übersicht zu ist.
    fn aussen(&self) -> (Ort, f32) {
        if self.als_fenster() { (kanten(self.fenster), if self.minimiert { 0.0 } else { 1.0 }) } else { self.klein() }
    }
}

/// Eine Karte gleitet: von wo nach wo, wie deckend, seit wann (ns), wie
/// lange (ms).
#[derive(Clone, Copy)]
struct Fahrt {
    von: (Ort, f32),
    nach: (Ort, f32),
    seit: u64,
    ms: u64,
}

impl Fahrt {
    fn steht(ort: Ort, deckung: f32) -> Fahrt {
        Fahrt { von: (ort, deckung), nach: (ort, deckung), seit: 0, ms: 0 }
    }

    fn fertig(&self, t: u64) -> bool {
        anteil(t, self.seit, self.ms) >= 1.0
    }

    fn bei(&self, t: u64) -> (Ort, f32) {
        let s = sanft(anteil(t, self.seit, self.ms));
        if s >= 1.0 {
            return self.nach;
        }
        (dazwischen(self.von.0, self.nach.0, s), self.von.1 + (self.nach.1 - self.von.1) * s)
    }
}

/// Teil (0–1) von `ms`, der seit `seit` um ist.
fn anteil(t: u64, seit: u64, ms: u64) -> f32 {
    if ms == 0 || !kern::fenster::BEWEGUNG.load(Relaxed) { 1.0 } else { (t.saturating_sub(seit) as f32 / (ms * 1_000_000) as f32).min(1.0) }
}

/// Zum Ende hin langsamer.
fn sanft(s: f32) -> f32 {
    1.0 - (1.0 - s) * (1.0 - s)
}

fn dazwischen(a: Ort, b: Ort, s: f32) -> Ort {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * s)
}

/// Eine Karte unter dem Finger: wie weit oben sie ist (Punkte) und wie weit
/// sie schon nachgegeben hat (0–1).
#[derive(Clone, Copy, Default, PartialEq)]
struct Griff {
    weg: f32,
    druck: f32,
}

impl Griff {
    fn nach(self, b: Griff, s: f32) -> Griff {
        Griff { weg: self.weg + (b.weg - self.weg) * s, druck: self.druck + (b.druck - self.druck) * s }
    }

    /// Wo die Karte dann steht, die sonst in `o` liegt.
    fn ort(self, [x0, y0, x1, y1]: Ort) -> Ort {
        let (dx, dy) = ((x1 - x0) * self.druck / KLEINER, (y1 - y0) * self.druck / KLEINER);
        let weg = self.weg * kern::mass::display().viertel() as f32 / 4.0;
        [x0 + dx, y0 + dy - weg, x1 - dx, y1 - dy - weg]
    }
}

/// Der Finger seit dem Aufsetzen.
struct Finger {
    von: (i32, i32),
    /// Karte darunter (Slot), ob es ihr Kreuz ist, und wie sie da stand
    karte: Option<(usize, bool, Griff)>,
    /// Weg nach oben; grösster Abstand vom Beginn (ein Tipp bleibt darunter)
    weg: i32,
    weit: i32,
    /// Er liegt auf seit (ns)
    seit: u64,
    /// Wo er in den letzten 100 ms war (y, ns)
    spur: Vec<(i32, u64)>,
}

impl Finger {
    fn neu((x, y): (i32, i32), karte: Option<(usize, bool, Griff)>) -> Finger {
        let t = sys::zeit_ns();
        Finger { von: (x, y), karte, weg: 0, weit: 0, seit: t, spur: vec![(y, t)] }
    }

    fn weiter(&mut self, (x, y): (i32, i32)) {
        self.weit = self.weit.max((self.von.0 - x).abs()).max((self.von.1 - y).abs());
        let jetzt = sys::zeit_ns();
        self.spur.retain(|p| p.1 + 100_000_000 > jetzt);
        self.spur.push((y, jetzt));
        // (am Kreuz erst, wenn es kein Tipp mehr ist)
        let neu = (self.von.1 - y).max(0);
        if self.karte.is_some_and(|k| !k.1) || neu > 8 || self.weg > 0 {
            self.weg = neu;
        }
    }

    fn y(&self) -> i32 {
        self.spur.last().map_or(self.von.1, |p| p.0)
    }

    /// Weggewischt, auch kurz und schnell? (Das Tempo über die ganze Spur:
    /// Kommen zwei Punkte nur knapp nacheinander an, war er nicht schneller)
    fn weggewischt(&self) -> bool {
        let (erster, letzter) = (self.spur[0], self.spur[self.spur.len() - 1]);
        let tempo = (erster.0 - letzter.0) as f32 * 1e6 / (letzter.1 - erster.1).max(30_000_000) as f32;
        self.weg >= WEG || self.weg >= WURF.0 && tempo > WURF.1
    }
}

/// Spalten und Reihen für `n` Fenster, Breite einer Spalte.
fn raster(n: i32) -> (i32, i32, i32) {
    let spalten = match n {
        0..=3 => n.max(1),
        4 => 2,
        5 | 6 => 3,
        7..=12 => 4,
        _ => 5,
    };
    let reihen = (n + spalten - 1) / spalten;
    // in zwei Reihen sind die Karten niedrig: Spalten näher zusammen
    (spalten, reihen, if reihen > 1 { (624 / spalten).min(236) } else { 624 / spalten })
}

/// Verteilt `n` Fenster (Breite, Höhe) auf Reihen: Lage der Karten ohne
/// Titel, jede im Seitenverhältnis ihres Fensters.
fn verteilen(gross: &[(i32, i32)]) -> Vec<Lage> {
    let n = gross.len() as i32;
    let (spalten, reihen, zb) = raster(n);
    let zh = (UNTEN - OBEN) / reihen.max(1);
    gross
        .iter()
        .enumerate()
        .map(|(i, &(w, h))| {
            let (s, r) = (i as i32 % spalten, i as i32 / spalten);
            // letzte Reihe mittig
            let in_reihe = if r == reihen - 1 { n - r * spalten } else { spalten };
            let x0 = 320 - in_reihe * zb / 2 + s * zb;
            let (pb, ph) = (zb - 20, zh - TITEL_H - 8);
            // höchstens 60 % der wahren Grösse
            let (w, h) = (w.max(1), h.max(1));
            let f = (pb * 1000 / w).min(ph * 1000 / h).min(600);
            let (kw, kh) = ((w * f / 1000).max(24), (h * f / 1000).max(16));
            (x0 + (zb - kw) / 2, OBEN + r * zh + (ph - kh) / 2 + 4, kw, kh)
        })
        .collect()
}

/// Auftrag für den Faden, der verkleinert: Ein neuer löst den alten ab.
static AUFTRAG: AtomicU32 = AtomicU32::new(0);
/// Die Übersicht soll zugehen: Ein Tipp auf eine Mitteilung öffnet etwas.
pub(crate) static ZU: AtomicBool = AtomicBool::new(false);
/// Wann ein Druck auf die Taskleiste sie zuletzt schloss (1/100 s).
static LEISTE_AB: AtomicU32 = AtomicU32::new(0);

/// Galt dieser Tipp auf die Taskleiste der Übersicht? (Sie geht schon beim
/// Drücken zu, der Tipp kommt erst beim Loslassen an.)
pub(crate) fn war_offen() -> bool {
    sys::zeitzaehler().wrapping_sub(LEISTE_AB.swap(0, Relaxed)) < 100 || kern::liste().iter().any(|p| p.name == "@uebersicht" && !p.endet)
}

struct Uebersicht {
    /// Slot des eigenen Fensters, sobald es da ist
    eigener: Option<usize>,
    b: i32,
    h: i32,
    /// über einem dunklen Bild auch im hellen Design die dunklen
    farben: &'static kern::thema::Farben,
    karten: Vec<Karte>,
    /// Breite einer Spalte: so viel Platz hat ein Titel
    spalte: i32,
    /// Diese Karte (Slot) fährt über den anderen
    oben: usize,
    /// So hat sie der Compositor
    gestellt: Vec<Bild>,
    /// „Alle schliessen“ steht im Fenster
    alle: bool,
    /// Das Fenster ist gezeichnet, aber noch nicht gemeldet (12.2)
    offen: bool,
}

impl Uebersicht {
    fn fenster(&self) {
        sys::fenster((self.b - 1) as u32, (self.h - 1) as u32, 0x01_000000, 0, Some("@uebersicht"));
    }

    /// Fensterliste neu lesen. Karten, die es schon gab, gleiten von dort, wo
    /// sie gerade sind; neue stehen als Fenster da.
    fn lesen(&mut self, eigen: u32) {
        let liste = crate::leiste::programmfenster(eigen);
        let (t, jetzt) = (sys::bild_zeit(), sys::zeit_ns());
        let vorher: Vec<(usize, Lage)> = self.karten.iter().map(|k| (k.slot, k.ziel)).collect();
        let mut neu: Vec<Karte> = liste
            .iter()
            .take(HOECHSTENS)
            .enumerate()
            .filter_map(|(i, f)| {
                let l = vorschau::lage(f.slot)?;
                let (cx, cy) = crate::leiste::fenster_eintrag_mitte(i);
                let fenster = if f.minimiert { (cx - 16, cy - 9, 32, 18) } else { l };
                let verdeckt = !f.minimiert && vorschau::verdeckt(f.slot);
                let k = match self.karten.iter().position(|k| k.slot == f.slot && k.titel == f.titel) {
                    Some(i) => {
                        let k = self.karten.swap_remove(i);
                        Karte { aktiv: f.aktiv, fenster, minimiert: f.minimiert, verdeckt, ziel: l, fahrt: Fahrt { von: k.fahrt.bei(t), nach: k.fahrt.nach, seit: jetzt, ms: RUECKEN_MS }, ..k }
                    }
                    None => Karte {
                        slot: f.slot,
                        titel: f.titel.clone(),
                        symbol: crate::symbole::ohne_platte(self.farben, crate::leiste::symbol_von(f.pid), 20),
                        aktiv: f.aktiv,
                        fenster,
                        minimiert: f.minimiert,
                        ziel: l,
                        // (wo sie herkommt, steht erst mit `ziel` fest)
                        fahrt: Fahrt { seit: 0, ms: RUECKEN_MS, ..Fahrt::steht(kanten(fenster), 0.0) },
                        griff: Griff::default(),
                        los: None,
                        fort: false,
                        steht: Steht::Nichts,
                        verdeckt,
                        bild: false,
                        // (die anderen warten nicht)
                        da: (!f.minimiert && !verdeckt).then_some(0),
                    },
                };
                Some(k)
            })
            .collect();
        // Seitenverhältnis des Fensters, auch wenn es minimiert ist
        let gross: Vec<(i32, i32)> = neu.iter().map(|k| (k.ziel.2, k.ziel.3)).collect();
        for (k, l) in neu.iter_mut().zip(verteilen(&gross)) {
            k.ziel = l;
            k.fahrt.nach = (kanten(l), 1.0);
            // eine neue
            if k.fahrt.seit == 0 {
                (k.fahrt.von, k.fahrt.seit) = (k.aussen(), jetzt);
            }
        }
        self.spalte = raster(gross.len() as i32).2;
        self.karten = neu;
        for (i, m) in MITTEN.iter().enumerate() {
            m.store(self.karten.get(i).map_or(0, |k| ((k.ziel.0 + k.ziel.2 / 2) as u32) << 16 | (k.ziel.1 + k.ziel.3 / 2) as u32), Relaxed);
        }
        let gleich = |k: &Karte| vorher.iter().any(|v| v.0 == k.slot && (v.1.2, v.1.3) == (k.ziel.2, k.ziel.3));
        self.bilder(|k| !gleich(k));
    }

    /// Diese Karten nebenher verkleinern lassen, dazu alle, die noch darauf
    /// warten: Die Anzeige zeichnet sie dann in einem Bruchteil der Zeit.
    fn bilder(&mut self, wer: impl Fn(&Karte) -> bool) {
        let Some(fuer) = self.eigener else { return };
        self.karten.iter_mut().for_each(|k| k.bild &= !wer(k));
        // (wer auf sein Bild wartet, zuerst)
        let mut liste = Vec::with_capacity(self.karten.len());
        for wartet in [true, false] {
            liste.extend(self.karten.iter().filter(|k| !k.bild && k.da.is_none() == wartet).map(|k| (k.slot, k.ziel)));
        }
        if liste.is_empty() {
            return;
        }
        let nr = AUFTRAG.fetch_add(1, Relaxed) + 1;
        let faden = move || {
            let halt = || AUFTRAG.load(Relaxed) != nr;
            for (slot, ziel) in liste {
                if halt() {
                    return;
                }
                vorschau::verkleinern(fuer, slot, ziel, &halt);
            }
        };
        if sys::faden(24, Box::new(faden)) < 0 {
            // (dann eben jedes Mal aus dem ganzen Fenster)
            let jetzt = sys::zeit_ns();
            self.karten.iter_mut().for_each(|k| (k.bild, k.da) = (true, k.da.or(Some(jetzt))));
        }
    }

    /// Der Hintergrund, soweit er in `l` liegt: Glas über dem Bild.
    fn grund_malen(&self, z: &mut Zeichner<'_>, l: Lage) {
        grund((self.b, self.h), &self.farben.leiste, z, l);
    }

    /// Alle Karten, die zur Zeit `t` nicht im Fenster selbst stehen, setzt der
    /// Compositor darüber. Das erste Mal zeigt auch das Fenster.
    fn zeigen(&mut self, t: u64) {
        for k in self.karten.iter_mut().filter(|k| !k.bild) {
            k.bild = self.eigener.is_some_and(|s| vorschau::bereit(s, k.slot, k.ziel));
            if k.bild {
                k.da = k.da.or(Some(t));
            }
        }
        let r = kern::mass::display().laenge(RUND);
        // (was der Finger hält oder was davonfliegt, liegt über den anderen)
        let rang = |k: &Karte| if k.ruht() { u32::from(k.slot == self.oben) } else { 2 };
        let mut neu = Vec::with_capacity(self.karten.len());
        for stufe in 0..3 {
            neu.extend(self.karten.iter().filter(|k| rang(k) == stufe && !k.fort && k.steht != Steht::Alles).map(|k| {
                let ([x0, y0, x1, y1], deckung) = k.bei(t);
                let [x, y] = [x0, y0].map(|v| v.round() as i32);
                Bild { slot: k.slot, ziel: (x, y, (x1.round() as i32 - x).max(1), (y1.round() as i32 - y).max(1)), r, deckung: (deckung * 32.0).round() as u32, glatt: false }
            }));
        }
        if neu != self.gestellt {
            vorschau::stellen(&neu);
            self.gestellt = neu;
        }
        if core::mem::take(&mut self.offen) {
            sys::neuzeichnen(2);
        }
    }

    /// Die Karten hängen am Finger, der noch von der Taskleiste nach oben
    /// wischt. Liefert, ob sie weiter sollen.
    fn am_finger(&mut self) -> bool {
        let (mut s, mut tempo, mut zuletzt) = (0.0f32, 0.0f32, None::<(f32, u64)>);
        let wege: Vec<((Ort, f32), Ort)> = self.karten.iter().map(|k| (k.fahrt.von, kanten(k.ziel))).collect();
        while let Some((_, y)) = sys::eingabe::beruehrung() {
            let (y, t) = (y as f32, sys::zeit_ns());
            if let Some((y0, t0)) = zuletzt.filter(|z| t > z.1) {
                // Punkte je ms, geglättet
                tempo += ((y0 - y) * 1e6 / (t - t0) as f32 - tempo) * 0.4;
            }
            zuletzt = Some((y, t));
            s = ((self.h as f32 - y) / HUB as f32).clamp(0.0, 1.0);
            for (k, (von, nach)) in self.karten.iter_mut().zip(&wege) {
                k.fahrt = Fahrt::steht(dazwischen(von.0, *nach, s), (von.1 + s * 1.3).min(1.0));
            }
            self.zeigen(t);
            sys::warten_bild();
        }
        let ab = sys::zeit_ns();
        for (k, (von, nach)) in self.karten.iter_mut().zip(&wege) {
            let von = if zuletzt.is_some() { k.fahrt.nach } else { *von };
            k.fahrt = Fahrt { von, nach: (*nach, 1.0), seit: ab, ms: 100 + (140.0 * (1.0 - s)) as u64 };
        }
        // (vor dem ersten Bild schon weg: kurz gewischt, also auf)
        zuletzt.is_none() || tempo > 0.15 || s > 0.4 && tempo > -0.15
    }

    /// Bewegt sich gerade etwas?
    fn bewegt(&self, t: u64) -> bool {
        self.karten.iter().any(|k| !k.fort && (!k.ruht() || !k.fahrt.fertig(t) || !k.bild || k.da(t) < 1.0))
    }

    /// Diese Karten aus dem Fenster selbst nehmen, damit sie sich bewegen
    /// können. `titel`: Er bleibt da.
    fn abheben(&mut self, wer: impl Fn(&Karte) -> bool, titel: bool) {
        let weg: Vec<usize> = (0..self.karten.len()).filter(|&i| wer(&self.karten[i]) && !matches!(self.karten[i].steht, Steht::Nichts)).filter(|&i| !titel || self.karten[i].steht != Steht::Titel).collect();
        if weg.is_empty() {
            return;
        }
        sys::neuzeichnen(3);
        sys::malen(|z| {
            for k in weg.iter().map(|&i| &self.karten[i]) {
                self.grund_malen(z, self.platz(k));
                if titel {
                    self.titel(z, k);
                }
            }
        });
        weg.iter().for_each(|&i| self.karten[i].steht = if titel { Steht::Titel } else { Steht::Nichts });
        self.zeigen(sys::bild_zeit());
        sys::neuzeichnen(2);
    }

    /// Ein Stück des ruhenden Bilds ins Fenster malen, unter die Karten, die
    /// noch darüber liegen. Liefert, ob noch etwas fehlt.
    fn weitermalen(&mut self) -> bool {
        if !self.alle {
            sys::malen(|z| self.alle_malen(z));
            self.alle = true;
            return true;
        }
        let ohne_bild = |k: &Karte| matches!(k.steht, Steht::Nichts | Steht::Titel) && !k.fort;
        if self.karten.iter().any(ohne_bild) {
            sys::malen(|z| {
                for k in self.karten.iter().filter(|k| ohne_bild(k)) {
                    if k.steht == Steht::Titel {
                        self.grund_malen(z, self.platz(k));
                    }
                    self.unter_karte(z, k);
                    self.titel(z, k);
                }
            });
            self.karten.iter_mut().filter(|k| ohne_bild(k)).for_each(|k| k.steht = Steht::Zeilen(0));
            return true;
        }
        let Some((i, von)) = self.karten.iter().enumerate().find_map(|(i, k)| if let Steht::Zeilen(n) = k.steht { (!k.fort).then_some((i, n)) } else { None }) else { return false };
        let k = &self.karten[i];
        let (x, y, w, h) = k.ziel;
        let bis = (von + STUECK).min(h);
        vorschau::malen(|z, fm| z.nur((x, y + von, w, bis - von), |z| fm.bild(z, Bild { slot: k.slot, ziel: k.ziel, r: RUND, deckung: 32, glatt: true })));
        if bis < h {
            self.karten[i].steht = Steht::Zeilen(bis);
            return true;
        }
        // Dasselbe Bild steht nun im Fenster selbst, dazu das Kreuz
        sys::neuzeichnen(3);
        sys::malen(|z| self.kreuz(z, &self.karten[i], false));
        self.karten[i].steht = Steht::Alles;
        self.zeigen(sys::bild_zeit());
        sys::neuzeichnen(2);
        true
    }

    /// Alles von vorn: Das Design oder der Hintergrund ist ein anderes.
    fn neu_malen(&mut self) {
        self.farben = aussehen(self.b, self.h);
        sys::neuzeichnen(1);
        self.fenster();
        sys::malen(|z| self.grund_malen(z, (0, 0, self.b, self.h)));
        self.alle = false;
        self.karten.iter_mut().for_each(|k| k.steht = Steht::Nichts);
        self.bilder(|_| true);
        self.offen = true;
        self.zeigen(sys::bild_zeit());
    }

    /// Schein um das aktive Fenster und Schatten.
    fn unter_karte(&self, z: &mut Zeichner<'_>, k: &Karte) {
        let (x, y, w, h) = k.ziel;
        if k.aktiv {
            ui::z_schleier(z, (x - 3, y - 3, w + 6, h + 6), RUND + 3, (kern::thema::akzent(), 256));
        }
        z.schatten(x, y, w, h, RUND, 9, 3, self.farben.schatten);
    }

    /// Titel mit Symbol, zusammen mittig unter der Karte.
    fn titel(&self, z: &mut Zeichner<'_>, k: &Karte) {
        let (x, y, w, h) = k.ziel;
        let platz = (w + 16).max(self.spalte - 8) - 26;
        let b = kern::glatt::breite(Schrift::KleinFett, &k.titel).min(platz);
        let (tx, ty) = (x + w / 2 - (b + 26) / 2, y + h + 5 + TITEL_H / 2);
        ui::z_symbol_mitte(z, &k.symbol, tx + 10, ty);
        ui::z_text(z, tx + 26, ty, platz, Schrift::KleinFett, &k.titel, self.farben.text);
    }

    fn alle_malen(&self, z: &mut Zeichner<'_>) {
        ui::z_glas(z, ALLE, ALLE.3 / 2, &self.farben.leiste, kern::glas::desktop().as_deref(), (0, 0), true);
        self.alle_beschriften(z);
    }

    fn alle_beschriften(&self, z: &mut Zeichner<'_>) {
        let (x, y, w, h) = ALLE;
        ui::z_mitte(z, x, y + h / 2, w, Schrift::KleinFett, t("Close all", "Alle schliessen"), self.farben.text);
    }

    /// Der Finger liegt auf „Alle schliessen“.
    fn alle_druck(&self) {
        sys::malen(|z| {
            ui::z_schleier(z, ALLE, ALLE.3 / 2, (self.farben.text, 40));
            self.alle_beschriften(z);
        });
    }

    fn kreuz(&self, z: &mut Zeichner<'_>, k: &Karte, druck: bool) {
        let (cx, cy) = (k.ziel.0 + k.ziel.2 - 6, k.ziel.1 + 6);
        z.scheibe(cx, cy, 26, if druck { ui::farben().rot } else { 0x30343C });
        ui::z_zeichen(z, cx, cy, 14, Zeichen::Zu, 0xFFFFFF);
    }

    /// Alles, was eine Karte im Fenster einnimmt.
    fn platz(&self, k: &Karte) -> Lage {
        let (x, y, w, h) = k.ziel;
        (x + w / 2 - self.spalte / 2, y - 8, self.spalte, h + 8 + TITEL_H + 2)
    }

    /// Karte (Slot) und ob es ihr Kreuz ist, für den Finger bei (x, y).
    fn treffer(&self, x: i32, y: i32) -> Option<(usize, bool, Griff)> {
        let (t, mass) = (sys::bild_zeit(), kern::mass::display());
        let da = |k: &&Karte| !k.fort && k.da.is_some() && k.los.is_none_or(|l| !l.2);
        self.karten.iter().filter(da).find_map(|k| {
            // (sie kann noch unterwegs sein)
            let (gx, gy) = (mass.kante(x) as f32, mass.kante(y) as f32);
            let (luft, titel) = (mass.laenge(6) as f32, mass.laenge(TITEL_H) as f32);
            let [x0, y0, x1, y1] = k.fahrt.bei(t).0;
            let kreuz = k.steht == Steht::Alles && [(gx, x1 - luft), (gy, y0 + luft)].iter().all(|(a, b)| (a - b).abs() <= mass.laenge(KREUZ / 2) as f32);
            let karte = (x0 - luft..x1 + luft).contains(&gx) && (y0 - luft..y1 + titel).contains(&gy);
            let griff = k.los.map_or(k.griff, |(g, seit, _)| g.nach(Griff::default(), sanft(anteil(t, seit, ZURUECK_MS))));
            (kreuz || karte).then_some((k.slot, kreuz, griff))
        })
    }

    fn karte(&mut self, slot: usize) -> Option<&mut Karte> {
        self.karten.iter_mut().find(|k| k.slot == slot)
    }

    /// Diese Karten gehen: Sie fliegen nach oben davon.
    fn fliegen(&mut self, wer: impl Fn(&Karte) -> bool) {
        self.abheben(&wer, false);
        let jetzt = sys::zeit_ns();
        self.karten.iter_mut().filter(|k| wer(k) && !k.fort).for_each(|k| k.los = Some((k.griff, jetzt, true)));
    }

    /// Was fertig zurückgeglitten oder davongeflogen ist. Liefert die Slots
    /// derer, die nun schliessen sollen.
    fn ankommen(&mut self, t: u64) -> Vec<usize> {
        let mut zu = Vec::new();
        for k in &mut self.karten {
            match k.los {
                Some((_, seit, true)) if anteil(t, seit, FLUG.1) >= 1.0 => {
                    (k.los, k.griff, k.fort) = (None, Griff::default(), true);
                    zu.push(k.slot);
                }
                Some((_, seit, false)) if anteil(t, seit, ZURUECK_MS) >= 1.0 => (k.los, k.griff) = (None, Griff::default()),
                _ => {}
            }
        }
        zu
    }

    /// Alle Fenster an ihren Platz, das in `oben` zuvorderst (wen es verdeckt,
    /// der vergeht an seinem). Danach endet das Programm.
    fn heim(&mut self, oben: usize) {
        if !kern::fenster::BEWEGUNG.load(Relaxed) {
            return;
        }
        self.oben = oben;
        if self.alle || self.karten.iter().any(|k| k.steht != Steht::Nichts) {
            sys::neuzeichnen(3);
            // (nur, wo etwas steht: der ganze Schirm kostet am Waveshare 60 ms)
            sys::malen(|z| {
                self.karten.iter().filter(|k| k.steht != Steht::Nichts).for_each(|k| self.grund_malen(z, self.platz(k)));
                if self.alle {
                    self.grund_malen(z, ALLE_PLATZ);
                }
            });
            self.karten.iter_mut().for_each(|k| k.steht = Steht::Nichts);
            self.zeigen(sys::bild_zeit());
            sys::neuzeichnen(2);
        }
        let (t, seit) = (sys::bild_zeit(), sys::zeit_ns());
        AUFTRAG.fetch_add(1, Relaxed);
        for k in &mut self.karten {
            k.verdeckt = !k.minimiert && vorschau::verdeckt(k.slot);
            let nach = k.aussen();
            // (von da, wo der Finger sie hatte)
            k.fahrt = Fahrt { von: if k.fort { (nach.0, 0.0) } else { k.bei(t) }, nach, seit, ms: HEIM_MS };
            (k.griff, k.los, k.fort, k.da) = (Griff::default(), None, false, Some(0));
        }
        loop {
            sys::warten_bild();
            let t = sys::bild_zeit();
            if self.karten.iter().all(|k| k.fahrt.fertig(t)) {
                return;
            }
            self.zeigen(t);
        }
    }

    /// Das Fenster in `slot` nach vorn holen (unter der Übersicht), dann
    /// fahren alle an ihren Platz.
    fn waehlen(&mut self, slot: usize) {
        crate::leiste::fenster_nach_vorn(slot);
        if let Some(k) = self.karte(slot).filter(|k| k.minimiert)
            && let Some(l) = vorschau::lage(slot)
        {
            (k.minimiert, k.fenster) = (false, l);
        }
        self.heim(slot);
    }
}

/// Niemand sieht die Karten mehr: Der Faden, der noch welche verkleinert, hört
/// auf. (Solange er läuft, läuft das Programm, und die Übersicht ginge nicht
/// wieder auf.)
impl Drop for Uebersicht {
    fn drop(&mut self) {
        AUFTRAG.fetch_add(1, Relaxed);
    }
}

/// Wozu der vorgezeichnete Grund passt.
fn merkmal() -> kern::glas::Merkmal {
    kern::glas::Merkmal::fest(kern::glas::Fuer::Uebersicht, &format!("{} {:?}", crate::leiste::aussehen_stand(), bildschirm()))
}

/// Der Hintergrund, soweit er in `l` liegt: Glas über dem Bild.
fn grund((b, h): (i32, i32), leiste: &Material, z: &mut Zeichner<'_>, l: Lage) {
    z.nur(l, |z| {
        // etwas grösser als der Bildschirm: ohne Kanten
        ui::z_glas(z, (-24, -24, b + 48, h + 48), 0, leiste, kern::glas::desktop().as_deref(), (0, 0), false);
        if kern::thema::STIL.load(Relaxed) != kern::thema::GLAS {
            // „Schlicht“: deckend – etwas dunkler, damit sich die Fenster abheben
            ui::z_schleier(z, (0, 0, b, h), 0, (ui::farben().text, 30));
        }
    });
}

fn aussehen(b: i32, h: i32) -> &'static Farben {
    kern::thema::farben_ueber(kern::glas::desktop().as_deref(), (0, 0, b, h))
}

/// Den Grund zeichnen, solange Ruhe ist: Erst beim Wischen kostete er am
/// Waveshare 60 ms, in denen sich nichts bewegte.
pub(crate) fn vorzeichnen(ruhig: &dyn Fn() -> bool) {
    let (b, sh) = bildschirm();
    let h = sh - LEISTE_H;
    let zu = merkmal();
    if kern::glas::merkbild_gilt(zu) || !kern::glas::merkbild_passt(b as usize, h as usize) {
        return;
    }
    let leiste = aussehen(b, h).leiste;
    kern::glas::merkbild_zeichnen(zu, (b as usize, h as usize), &mut |z| {
        const STREIFEN: i32 = 48;
        for y in (0..h).step_by(STREIFEN as usize) {
            if ruhig() {
                grund((b, h), &leiste, z, (0, y, b, STREIFEN.min(h - y)));
            }
        }
        ruhig()
    });
}

/// Programm `@uebersicht`.
pub fn programm() {
    let eigen = kern::eigene_pid().unwrap_or(0);
    if kern::thema::oldschool() || kern::liste().iter().any(|p| p.name == "@uebersicht" && p.pid != eigen && !p.endet) {
        return;
    }
    let (b, sh) = bildschirm();
    let h = sh - LEISTE_H;
    let farben = aussehen(b, h);
    let mut u = Uebersicht { eigener: None, b, h, farben, karten: Vec::new(), spalte: 0, oben: usize::MAX, gestellt: Vec::new(), alle: false, offen: true };
    u.lesen(eigen);
    // das aktive Fenster liegt beim Auseinanderfahren oben
    let Some(aktiv) = u.karten.iter().find(|k| k.aktiv).or(u.karten.first()).map(|k| k.slot) else { return };
    u.oben = aktiv;
    sys::maske(0x25);
    sys::neuzeichnen(1);
    sys::fensterebene(2, u32::MAX, 1);
    let fertig = kern::glas::merkbild_zeigen(kern::glas::Fuer::Uebersicht, merkmal().umstand, (b, h), "@uebersicht").is_some();
    if !fertig {
        u.fenster();
    }
    u.eigener = vorschau::hier();
    u.bilder(|_| true);
    sys::zeichenflaeche_setzen(Some((0, 0, b, h)));
    // (gleich ins eigene Fenster: Daneben fertig machen und hineinkopieren
    // kostete am Waveshare noch einmal so viel, bis sich etwas rührte)
    if !fertig {
        sys::malen(|z| u.grund_malen(z, (0, 0, b, h)));
    }
    if !u.am_finger() {
        return u.heim(aktiv);
    }

    let mut zug = Zug::neu((0, 0, b, h));
    let mut finger: Option<Finger> = None;
    // geschlossen, aber noch in der Liste: (Slot, seit, lag in der Leiste)
    let mut geht: Vec<(usize, u32, bool)> = Vec::new();
    let still = crate::uhr::KLINGELN.load(Relaxed) == 0;
    ZU.store(false, Relaxed);
    loop {
        // Was sich bewegt, rückt mit jedem Bild weiter; ruht alles, entsteht
        // Stück für Stück das ruhende Bild
        u.zeigen(sys::bild_zeit());
        let ereignis = if finger.is_some() || u.bewegt(sys::bild_zeit()) {
            sys::warte_bild()
        } else if u.weitermalen() {
            sys::pruefe_ereignis()
        } else {
            sys::warte_ereignis_max(5)
        };
        if ereignis == 1 {
            u.neu_malen();
        }
        // gesperrt (Leerlauf): nach dem Entsperren soll der Desktop da sein.
        // Klingelt es, ist das Fenster der Uhr zu sehen und nicht seine Karte
        if crate::sperre::GESPERRT.load(Relaxed) || ZU.load(Relaxed) || still && crate::uhr::KLINGELN.load(Relaxed) != 0 {
            return;
        }
        let tasten = sys::maus(3);
        // Druck auf die Taskleiste: Platz machen
        if tasten & 1 << 8 != 0 && (sys::maus(0) & 0xFFFF) as i32 >= h {
            LEISTE_AB.store(sys::zeitzaehler(), Relaxed);
            return;
        }
        match zug.schritt(tasten) {
            Zugbild::Zieht(x, y) => match &mut finger {
                None => {
                    let karte = u.treffer(x, y);
                    match karte {
                        Some((slot, true, _)) => _ = sys::malen(|z| u.karten.iter().filter(|k| k.slot == slot).for_each(|k| u.kreuz(z, k, true))),
                        None if u.alle && auf_alle((x, y)) => u.alle_druck(),
                        _ => {}
                    }
                    finger = Some(Finger::neu((x, y), karte));
                }
                Some(f) => f.weiter((x, y)),
            },
            Zugbild::Los => {
                let Some(f) = finger.take() else { continue };
                match f.karte {
                    Some((slot, _, _)) if f.weggewischt() => u.fliegen(|k| k.slot == slot),
                    // nicht weit genug: zurück
                    Some((slot, kreuz, _)) if f.weit > 8 => {
                        let jetzt = sys::zeit_ns();
                        if kreuz {
                            u.abheben(|k| k.slot == slot, true);
                        }
                        if let Some(k) = u.karte(slot) {
                            k.los = Some((k.griff, jetzt, false));
                        }
                    }
                    Some((slot, true, _)) => u.fliegen(|k| k.slot == slot),
                    Some((slot, false, _)) => return u.waehlen(slot),
                    None if auf_alle(f.von) && f.weit <= 8 => u.fliegen(|_| true),
                    None if auf_alle(f.von) => {
                        sys::malen(|z| {
                            u.grund_malen(z, ALLE_PLATZ);
                            u.alle_malen(z);
                        });
                    }
                    None if f.weit <= 8 => return u.heim(aktiv),
                    None => {}
                }
            }
            Zugbild::Nichts => {}
        }
        // Die Karte unter dem Finger: gibt nach und folgt ihm
        if let Some(f) = &finger
            && let Some((slot, kreuz, ab)) = f.karte
            && (!kreuz || f.weg > 0)
        {
            let druck = (ab.druck + anteil(sys::bild_zeit(), f.seit, DRUCK_MS)).min(1.0);
            let weg = (ab.weg + (f.von.1 - f.y()) as f32).max(0.0);
            if let Some(k) = u.karte(slot) {
                (k.griff, k.los) = (Griff { weg, druck }, None);
            }
            u.abheben(|k| k.slot == slot, true);
        }
        for slot in u.ankommen(sys::bild_zeit()) {
            // wie der Tipp auf das Kreuz: das Programm schliesst selbst
            crate::leiste::schliessen(slot);
            geht.push((slot, sys::zeitzaehler(), u.karte(slot).is_some_and(|k| k.minimiert)));
        }
        // Fenster dazu oder weg?
        let liste = crate::leiste::programmfenster(eigen);
        let in_leiste = |g: &(usize, u32, bool)| !g.2 && liste.iter().any(|f| f.slot == g.0 && f.minimiert);
        let slots: Vec<usize> = liste.iter().take(HOECHSTENS).map(|f| f.slot).collect();
        if !slots.iter().copied().eq(u.karten.iter().map(|k| k.slot)) {
            geht.retain(|g| slots.contains(&g.0));
            if finger.as_ref().and_then(|f| f.karte).is_some_and(|k| !slots.contains(&k.0)) {
                finger = None;
            }
            u.abheben(|_| true, false);
            u.lesen(eigen);
            if u.karten.is_empty() {
                return;
            }
        } else if let Some(i) = geht.iter().position(in_leiste) {
            // Die Uhr mit laufendem Timer geht beim X in die Leiste: Ihre
            // Karte ist gleich wieder da
            let slot = geht.swap_remove(i).0;
            if let Some(k) = u.karte(slot) {
                (k.fort, k.steht) = (false, Steht::Nichts);
                k.fahrt.nach = k.klein();
                k.fahrt.seit = 0;
            }
            u.abheben(|_| true, false);
            u.lesen(eigen);
        } else if let Some(&(slot, ..)) = geht.iter().find(|g| sys::zeitzaehler().wrapping_sub(g.1) > 120) {
            // Schliesst nicht: Es warnt vor Ungespeichertem. Nach vorn damit,
            // hinter der Übersicht sieht das niemand, und ein zweiter Wisch
            // gälte schon als „verwerfen“
            return u.waehlen(slot);
        }
        if kern::thema::oldschool() {
            return;
        }
    }
}

/// Liegt (x, y) auf „Alle schliessen“?
fn auf_alle((x, y): (i32, i32)) -> bool {
    (ALLE.0..ALLE.0 + ALLE.2).contains(&x) && (ALLE.1 - 4..ALLE.1 + ALLE.3 + 4).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn karten_passen_und_ueberlappen_nicht() {
        for n in 1..=HOECHSTENS {
            let gross: Vec<(i32, i32)> = (0..n).map(|i| [(636, 304), (300, 200), (400, 306)][i % 3]).collect();
            let l = verteilen(&gross);
            assert_eq!(l.len(), n);
            for (i, a) in l.iter().enumerate() {
                assert!(a.0 >= 8 && a.0 + a.2 <= 632 && a.1 >= OBEN && a.1 + a.3 + TITEL_H <= UNTEN + 6, "{n}/{i}: {a:?}");
                // Seitenverhältnis bleibt (auf einen Punkt)
                let (w, h) = gross[i];
                assert!((a.2 * h - a.3 * w).abs() <= w.max(h) * 2, "{a:?} {w}x{h}");
                for b in &l[i + 1..] {
                    assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 + TITEL_H <= b.1 || b.1 + b.3 + TITEL_H <= a.1, "{n}: {a:?} {b:?}");
                }
            }
        }
    }
}
