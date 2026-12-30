//! Touch-Gesten → Kern-Eingaben (Auftrag Abschnitt 4).
//!
//! * Tippen (kurz, kaum bewegt) = Linksklick an der Stelle.
//! * Halten ≥ 600 ms ohne Bewegung = Rechtsklick (Kontextmenü).
//! * Bewegung in den ersten 300 ms = Wischen → Scrollen (Funktion 37.7,
//!   Finger nach oben = Inhalt nach unten, wie das Mausrad).
//!   Mit Schwung losgelassen rollt eine Liste aus (Z81; nicht im Stil
//!   „KolibriOS“); ein Tipp hält sie an. Listen, die sich beim Kern gemeldet
//!   haben, rollt der ohne ihr Programm (H6, [`kern::rollflaeche`]).
//!   Seiten (Kalender, PDF, Bilder) schiebt er ebenso zur Seite, sie hängen
//!   am Finger ([`kern::blaettern`]).
//! * Vom linken Rand hereinwischen = eine Ebene zurück, wo das Programm es
//!   anbietet (Z100; nicht im Stil „KolibriOS“).
//! * Halten 300–600 ms, dann bewegen = Ziehen mit gedrückter linker Taste
//!   (Schieberegler, Markieren).
//! * Titelleiste ziehen = Fenster verschieben; Doppeltipp auf die
//!   Titelleiste = maximieren/wiederherstellen.
//! * Zwei Finger auseinander/zusammen = Zoom (an das aktive Fenster).
//!   Bleiben beide liegen, sind es zwei Tipps kurz nacheinander (Z130).
//! * In einer Zeichenfläche (`sys::zeichenflaeche_setzen`, Malen) zieht
//!   der Finger sofort mit gedrückter linker Taste.
//! * Fenster mit `sys::finger_selbst` (Bildschirmtastatur, Z129) bekommen
//!   jeden Finger einzeln und deuten ihn selbst.
//!
//! Touchpad-Modus (zuschaltbar, für winzige Ziele in alten Programmen):
//! Finger bewegt den Zeiger relativ (×1,5), Tippen klickt am Zeiger, Halten
//! = Rechtsklick, Tippen und gleich wieder aufsetzen = Ziehen mit gedrückter
//! Taste, zwei Finger = Scrollen.
//!
//! Koordinaten logisch (640×360). Zeit in ms von aussen (testbar).

use kern::rollflaeche::Griff;
use kern::schau::Zug;
use kern::sys::eingabe;

pub const TIPP_MS: u64 = 300;
pub const HALTEN_MS: u64 = 600;
pub const DOPPEL_MS: u64 = 450;
/// Bewegung, ab der kein Tippen mehr vorliegt (logische px, ≈ 1,4 mm).
pub const SCHWELLE: i32 = 8;
/// So weit darf ein ruhender Finger auf einer Titelleiste zittern, danach
/// folgt ihm das Fenster. War es doch ein Tipp, springt es zurück.
const ZITTERN: i32 = 1;
/// Bewegt sich ein Finger, ohne dass schon feststeht, was daraus wird (Tipp
/// oder Wischen)? Für die Messung: Darauf kann nichts reagieren.
pub static UNENTSCHIEDEN: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Wischweg je Scrollschritt (logische px).
pub use kolibri::ui::SCROLL_SCHRITT;
/// Der Finger zieht ein Fenster oder einen Inhalt, den der Kern selbst rollt,
/// oder ist kurz davor: Jede Lage braucht ein neues Bild, und das beginnt am
/// besten genau mit dem Bildwechsel (`pudding_core::bildfolge`).
pub static HAENGT_AM_FINGER: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// So nah am linken Rand beginnt das Zurückwischen.
pub const RAND: i32 = kern::blaettern::RAND;
/// So lange bleibt die Taste bei Tippen/Halten gedrückt (wie ein Mausklick;
/// Programme fragen den Zustand mit 37.2 ab).
pub const KLICK_MS: u64 = 80;
/// So lange wartet ein Tipp höchstens auf die Bildschirmtastatur.
const TASTATUR_MS: u64 = 400;
/// Ist das Programm eines Eingabefelds gerade beschäftigt, zählt das erst, wenn
/// es hinsieht (höchstens so lange nach dem Tipp): Sonst sähe es ihn nie, und
/// die Bildschirmtastatur bliebe weg.
const KLICK_WARTET_MS: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zustand {
    Frei,
    Unklar { start: (i32, i32), t0: u64 },
    /// `rolle`: So weit bewegt der Kern den Inhalt selbst; `quer`: Es begann
    /// eher waagrecht (das erfährt sonst das Programm)
    Wischen { start: (i32, i32), letzt: (i32, i32), rolle: Zug, quer: bool },
    /// Eine Seite hängt am Finger, der bei `start` aufsetzte.
    Blatt { start: (i32, i32), letzt: (i32, i32) },
    /// Z100: vom linken Rand herein, `weg` bisher
    Rand { start: (i32, i32), weg: i32 },
    /// `start`: Er setzte auf einer Zeichenfläche auf und ruht noch dort (das
    /// kann ein Tippen sein)
    Ziehen { start: Option<(i32, i32)>, letzt: (i32, i32) },
    Kopf { slot: usize, start: (i32, i32), letzt: (i32, i32), bewegt: bool },
    /// Hat schon lange gedrückt; liegt noch bei …
    Gehalten((i32, i32)),
    /// Z130: Zwei Finger liegen, noch keiner hat sich bewegt; der frühere
    /// zuerst
    Paar { start: [(i32, i32); 2], t0: [u64; 2] },
    Zwei { letzter: f32 },
    /// Nach zwei Fingern: warten, bis alle los sind.
    Auslaufen,
    /// Z129: Das Fenster in diesem Slot nimmt die Finger selbst; ihre letzte
    /// Lage. `fremd`: Finger, die ihm nicht gelten, wo und wann sie
    /// aufsetzten (0 = kein Tipp mehr)
    Selbst { slot: usize, letzt: [Option<(i32, i32)>; 2], fremd: [Option<((i32, i32), u64)>; 2] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tp {
    Frei,
    Auf { letzt: (i32, i32), start: (i32, i32), t0: u64, ziehen: bool, bewegt: bool, rest: (i32, i32) },
    Gehalten,
    Zwei { mitte: (i32, i32), rest: (i32, i32) },
}

/// Zeigerbewegung je Fingerweg (Touchpad-Modus), in Zehnteln.
pub const TP_FAKTOR: i32 = 15;

pub struct Gesten {
    zustand: Zustand,
    tp: Tp,
    letzter_tp_tipp: u64,
    letzter_kopf_tipp: Option<(u64, usize)>,
    /// Noch loszulassender Klick: (ab Zeit, Stelle).
    offen: Option<(u64, (i32, i32))>,
    /// Tipp, der noch wartet (höchstens bis …): Erst schreibt die
    /// Bildschirmtastatur den Buchstaben davor, sonst fehlte er in dem, was
    /// der Tipp abschickt. Dazu, was dort lag.
    spaeter: Option<(u64, (i32, i32), kern::fenster::Tippziel)>,
    /// Letzter Klick: Zeit, Stelle und was dort lag
    klick_davor: (u64, (i32, i32), kern::fenster::Tippziel),
    /// Lag im letzten Schritt ein Finger auf?
    vorher: bool,
    /// Z81: Auslaufen nach dem Wischen (am Gerät an; Tests prüfen es eigens)
    pub mit_schwung: bool,
    /// Tempo beim Wischen (px/ms, geglättet) und Zeit der letzten Bewegung
    tempo: (f32, f32),
    bewegt_ab: u64,
    lauf: Option<Lauf>,
    /// Z75: Finger zeigt direkt auf die Stelle, auch im Touchpad-Modus
    /// (Fernbedienung: dort klickt man auf das Bild selbst)
    pub direkt: bool,
    /// So lange liegt der ferne Finger nach der Uhr des Browsers
    /// ([`crate::fern::finger`]); None = am Gerät
    pub liegt: Option<u32>,
    /// Zeit des letzten Takts für Listen und Blätter (ms)
    takt: u64,
}

impl Default for Gesten {
    fn default() -> Gesten {
        Gesten {
            zustand: Zustand::Frei,
            tp: Tp::Frei,
            letzter_tp_tipp: 0,
            letzter_kopf_tipp: None,
            offen: None,
            spaeter: None,
            klick_davor: Default::default(),
            vorher: false,
            mit_schwung: false,
            tempo: (0.0, 0.0),
            bewegt_ab: 0,
            lauf: None,
            direkt: false,
            liegt: None,
            takt: 0,
        }
    }
}

fn abstand(a: (i32, i32), b: (i32, i32)) -> i32 {
    (a.0 - b.0).abs().max((a.1 - b.1).abs())
}

/// Luftlinie zwischen zwei Fingern (für den Zoom).
fn weite(a: (i32, i32), b: (i32, i32)) -> f32 {
    (((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)) as f32).sqrt().max(1.0)
}

/// Z81: Inhalt rollt nach dem Loslassen aus.
#[derive(Clone, Copy, Debug)]
struct Lauf {
    /// Tempo (px/ms) je Achse
    v: (f32, f32),
    /// noch nicht gerollter Rest (px)
    rest: (f32, f32),
    t: u64,
}

/// Ab diesem Tempo (px/ms) rollt der Inhalt aus, und so schnell höchstens.
const SCHWUNG_AB: f32 = 0.25;
const SCHWUNG_MAX: f32 = 3.0;
/// Abklingzeit (ms): nach dieser Zeit ist das Tempo auf gut ein Drittel.
const SCHWUNG_TAU: f32 = 325.0;
/// Eine Rollfläche nimmt jedes Tempo mit, das kein Zittern ist: Sie bleibt
/// ohnehin weich stehen.
const ROLLE_AB: f32 = 0.05;

/// Was vom Weg eines Wischs das Programm erfährt, wenn der Kern `rolle` davon
/// übernimmt.
fn rest(rolle: Zug, quer: bool, (x, y): (i32, i32)) -> Option<(i32, i32)> {
    match rolle {
        Zug::Nichts => Some((x, y)),
        Zug::Hoch => quer.then_some((x, 0)),
        Zug::Beide => None,
    }
}

impl Gesten {
    /// Ein Abtastschritt: `t` in ms, bis zu zwei Finger.
    pub fn schritt(&mut self, t: u64, p: [Option<(i32, i32)>; 2]) {
        let vorher = self.vorher;
        if let Some(q) = p[0].or(p[1]).filter(|_| !vorher) {
            eingabe::aufgesetzt(q.0, q.1);
        }
        self.schritt_innen(t, p);
        // (auch ein Wisch ist eine Berührung: Er zählte nicht, und mitten im
        // Blättern zeichneten sich Startmenü und Tastatur vor)
        if self.vorher != vorher {
            kern::fenster::BERUEHRT.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        let unentschieden = match self.zustand {
            Zustand::Unklar { .. } | Zustand::Paar { .. } => vorher && self.vorher,
            // Ein Finger, der auf der Titelleiste nur ruht, zeigt nichts
            Zustand::Kopf { start, letzt, .. } => start == letzt,
            _ => false,
        };
        UNENTSCHIEDEN.store(unentschieden, core::sync::atomic::Ordering::Relaxed);
        let zieht = match (self.zustand, p[0].or(p[1])) {
            (Zustand::Kopf { .. } | Zustand::Rand { .. }, Some(_)) => true,
            // (bleibt dem Programm nichts zu tun, bewegt der Kern den Inhalt)
            (Zustand::Wischen { rolle, quer, .. }, Some(_)) => rest(rolle, quer, (0, 0)).is_none(),
            (Zustand::Unklar { start, .. }, Some(q)) => abstand(start, q) > 1,
            _ => false,
        };
        HAENGT_AM_FINGER.store(zieht, core::sync::atomic::Ordering::Relaxed);
        // (was von selbst weiterläuft, rechnet mit der Zeit, zu der das Bild
        // dran ist)
        self.takt = self.takt.max(if p == [None, None] { t + kern::bildtakt::voraus_ms() } else { t });
        let t = self.takt;
        eingabe::roll_takt(t, matches!(self.zustand, Zustand::Unklar { .. } | Zustand::Wischen { .. }));
        eingabe::blatt_takt(t, matches!(self.zustand, Zustand::Blatt { .. }));
        // Fingerlage für Rückmeldungen beim Aufsetzen (Bildschirmtastatur) –
        // erst nach Klick und Loslassen dieses Schritts, beim Tippen die
        // Aufsetzstelle (dort klickt es beim Loslassen)
        let lage = match self.zustand {
            Zustand::Unklar { start, .. } if p[0].or(p[1]).is_some() => Some(start),
            _ => p[0].or(p[1]),
        };
        eingabe::beruehrung_setzen(lage);
        // Z81: Knopf unter dem Finger hervorheben, solange es ein Tippen sein
        // kann; der Titel eines Fensters zählt mit (Schliessen, Minimieren)
        let finger = p[0].or(p[1]).is_some();
        match self.zustand {
            Zustand::Unklar { start, .. } | Zustand::Ziehen { start: Some(start), .. } if finger => eingabe::leuchten(Some(start)),
            Zustand::Paar { start, .. } if finger => eingabe::leuchten(Some(start[1])),
            // (dort leuchtet nichts mehr; ein leeres Fenster auf Vorrat ist
            // jetzt für die nächste Seite da)
            Zustand::Blatt { .. } if finger => {}
            _ if finger => eingabe::leuchten_aus(),
            _ => eingabe::leuchten(None),
        }
    }

    /// Tempo glätten; ohne Bewegung klingt es ab.
    fn tempo_messen(&mut self, t: u64, letzt: (i32, i32), q: (i32, i32)) {
        let dt = t.saturating_sub(self.bewegt_ab);
        if q != letzt || dt > 60 {
            let d = dt.max(1) as f32;
            let g = (d / 40.0).min(1.0);
            let v = ((q.0 - letzt.0) as f32 / d, (q.1 - letzt.1) as f32 / d);
            self.tempo = (self.tempo.0 + (v.0 - self.tempo.0) * g, self.tempo.1 + (v.1 - self.tempo.1) * g);
            self.bewegt_ab = t;
        }
    }

    /// Zweimal schnell getippt, und dazwischen ging dort ein Fenster auf oder
    /// zu, ein Dialog davor, oder es steht ein anderer Knopf da: Der zweite
    /// Tipp galt nicht dem, was jetzt da ist.
    fn nachgetippt(&mut self, t: u64, p: (i32, i32)) -> bool {
        let (t0, p0, davor) = self.klick_davor;
        let ja = t.saturating_sub(t0) < 350 && abstand(p, p0) < 24 && eingabe::tippziel(p0.0, p0.1).anders_als(&davor);
        if ja {
            self.klick_davor.0 = t;
        }
        ja
    }

    /// Tippen an der Stelle `p`; ein noch gedrückter Klick endet vorher.
    fn klick(&mut self, t: u64, p: (i32, i32)) {
        if let Some((_, q)) = self.offen.take() {
            eingabe::maus(q.0, q.1, 0);
        }
        if self.nachgetippt(t, p) {
            return;
        }
        // (wartet schon einer, war er zuerst)
        self.nachholen(t);
        if eingabe::tastatur_offen() {
            self.spaeter = Some((t + TASTATUR_MS, p, eingabe::tippziel(p.0, p.1)));
        } else {
            self.klicken(t, p);
        }
    }

    /// Der wartende Tipp – ausser, der Buchstabe davor hat das Fenster unter
    /// ihm geschlossen (Eingabetaste): Dann träfe er das dahinter.
    fn nachholen(&mut self, t: u64) {
        if let Some((_, q, ziel)) = self.spaeter.take()
            && !eingabe::tippziel(q.0, q.1).anderes_fenster(&ziel)
            && !self.nachgetippt(t, q)
        {
            self.klicken(t, q);
        }
    }

    fn klicken(&mut self, t: u64, p: (i32, i32)) {
        // (noch gedrückt, ginge dieser Druck unter)
        if let Some((_, q)) = self.offen.take() {
            eingabe::maus(q.0, q.1, 0);
        }
        self.klick_davor = (t, p, eingabe::tippziel(p.0, p.1));
        eingabe::maus(p.0, p.1, 1);
        if eingabe::knopf_gedrueckt() {
            // Z95: ein Knopf gilt sofort – er zählt beim Loslassen, und die
            // gehaltene Taste sieht niemand an
            eingabe::maus(p.0, p.1, 0);
        } else {
            self.offen = Some((t + KLICK_MS, p));
        }
    }

    fn lang_druecken(&mut self, t: u64, p: (i32, i32)) {
        eingabe::maus(p.0, p.1, 2);
        self.offen = Some((t + KLICK_MS, p));
    }

    /// Was gerade läuft, beenden (das Touchpad übernimmt mitten darin).
    fn abbrechen(&mut self) {
        match core::mem::replace(&mut self.zustand, Zustand::Frei) {
            Zustand::Selbst { slot, letzt, fremd } => {
                for nr in 0..2 {
                    if let Some(a) = letzt[nr].filter(|_| fremd[nr].is_none()) {
                        eingabe::finger(slot, nr, kern::fenster::FingerArt::Zu, a);
                    }
                }
            }
            Zustand::Ziehen { letzt, .. } => eingabe::maus(letzt.0, letzt.1, 0),
            Zustand::Rand { .. } => eingabe::zurueck_zeigen(None),
            _ => {}
        }
    }

    /// Z81: Ausrollen: Wischschritte mit abnehmendem Tempo.
    fn auslaufen(&mut self, t: u64) {
        let Some(mut l) = self.lauf else { return };
        let dt = t.saturating_sub(l.t).min(100) as f32;
        l.t = t;
        let ab = (-dt / SCHWUNG_TAU).exp();
        // Weg = Fläche unter der abklingenden Kurve
        let weg = |v: f32, r: f32| r + v * SCHWUNG_TAU * (1.0 - ab);
        l.rest = (weg(l.v.0, l.rest.0), weg(l.v.1, l.rest.1));
        l.v = (l.v.0 * ab, l.v.1 * ab);
        let (sx, sy) = (l.rest.0 as i32, l.rest.1 as i32);
        if sx != 0 || sy != 0 {
            eingabe::scroll_px(-sx, -sy, false);
            l.rest = (l.rest.0 - sx as f32, l.rest.1 - sy as f32);
        }
        self.lauf = (l.v.0.abs().max(l.v.1.abs()) > 0.03).then_some(l);
    }

    fn schritt_innen(&mut self, t: u64, p: [Option<(i32, i32)>; 2]) {
        use Zustand::*;
        // Klick loslassen, sobald er lange genug gedrückt war oder ein Finger neu
        // aufsetzt (nicht, solange derselbe Finger noch liegt: Halten im Touchpad-Modus)
        let jetzt = p[0].is_some() || p[1].is_some();
        let neu_auf = jetzt && !self.vorher;
        self.vorher = jetzt;
        if let Some((ab, q)) = &mut self.offen
            && t < self.klick_davor.0 + KLICK_WARTET_MS
            && eingabe::druck_wartet(q.0, q.1)
        {
            *ab = (*ab).max(t + KLICK_MS);
        }
        if let Some((ab, q)) = self.offen
            && (t >= ab || neu_auf)
        {
            eingabe::maus(q.0, q.1, 0);
            self.offen = None;
        }
        if let Some((bis, ..)) = self.spaeter
            && (t >= bis || !eingabe::tastatur_offen())
        {
            self.nachholen(t);
        }
        if eingabe::touchpad() && !self.direkt {
            self.lauf = None;
            self.abbrechen();
            self.touchpad(t, p);
            return;
        }
        if self.lauf.is_some() {
            let q = p[0].or(p[1]).filter(|_| neu_auf);
            if q.is_some_and(|q| !eingabe::im_aktiven(q.0, q.1)) {
                // Tipp auf etwas anderes (Taskleiste, Tastatur, Titel): gilt
                self.lauf = None;
            } else if let Some(q) = q {
                // Finger hält den rollenden Inhalt an: kein Tippen, aber
                // Weiterwischen geht
                self.lauf = None;
                self.tempo = (0.0, 0.0);
                self.zustand = Wischen { start: q, letzt: q, rolle: Zug::Nichts, quer: false };
                self.bewegt_ab = t;
                return;
            } else {
                self.auslaufen(t);
            }
        }
        if self.zustand == Frei
            && let Some((q, slot)) = p.iter().flatten().find_map(|q| Some((*q, eingabe::finger_fenster(q.0, q.1)?)))
        {
            if neu_auf && self.nachgetippt(t, q) {
                // (die Tastatur kam eben erst unter den Finger)
                self.zustand = Auslaufen;
                return;
            }
            self.zustand = Selbst { slot, letzt: [None, None], fremd: [None, None] };
        }
        if let Selbst { slot, letzt, mut fremd } = self.zustand {
            use kern::fenster::FingerArt::*;
            for (nr, (vor, nach)) in letzt.into_iter().zip(p).enumerate() {
                match (vor, nach) {
                    (None, Some(q)) if eingabe::finger_fenster(q.0, q.1) == Some(slot) => {
                        fremd[nr] = None;
                        eingabe::finger(slot, nr, Auf, q);
                    }
                    (None, Some(q)) => {
                        // Tipp auf etwas anderes, während der vorige Finger noch
                        // auf der Tastatur liegt: dessen Buchstabe zählt zuerst
                        let anderer = 1 - nr;
                        if let Some(a) = letzt[anderer].filter(|_| fremd[anderer].is_none()) {
                            eingabe::finger(slot, anderer, Zu, a);
                            fremd[anderer] = Some((a, 0));
                        }
                        fremd[nr] = Some((q, t));
                    }
                    (Some(a), Some(q)) => match &mut fremd[nr] {
                        Some((start, ab)) => {
                            if abstand(*start, q) > SCHWELLE {
                                *ab = 0;
                            }
                        }
                        None if a != q => eingabe::finger(slot, nr, Bewegt, q),
                        None => {}
                    },
                    (Some(a), None) => match fremd[nr].take() {
                        Some((start, ab)) => {
                            if ab != 0 && t.saturating_sub(ab) < HALTEN_MS {
                                self.klick(t, start);
                            }
                        }
                        None => eingabe::finger(slot, nr, Zu, a),
                    },
                    (None, None) => {}
                }
            }
            self.zustand = if jetzt { Selbst { slot, letzt: p, fremd } } else { Frei };
            return;
        }
        // Zwei Finger: Zoom
        if let (Some(a), Some(b)) = (p[0], p[1]) {
            let d = weite(a, b);
            match self.zustand {
                // der zweite Finger ist der weiter weg vom ersten
                Unklar { start, t0 } => {
                    let zweiter = if abstand(a, start) <= abstand(b, start) { b } else { a };
                    self.zustand = Paar { start: [start, zweiter], t0: [t0, t] };
                }
                // ein ruhender Daumen am Rand hindert den anderen Finger nicht
                Gehalten(start) => {
                    let zweiter = if abstand(a, start) <= abstand(b, start) { b } else { a };
                    self.zustand = Paar { start: [start, zweiter], t0: [0, t] };
                }
                Frei => self.zustand = Paar { start: [a, b], t0: [t, t] },
                Paar { start: [s0, s1], .. } => {
                    let bewegt = |q| abstand(q, s0).min(abstand(q, s1)) > SCHWELLE;
                    if bewegt(a) || bewegt(b) {
                        // doch ein Zoom: von der ersten Weite an
                        eingabe::zoom((d / weite(s0, s1) * 1000.0) as u32, (a.0 + b.0) / 2, (a.1 + b.1) / 2);
                        self.zustand = Zwei { letzter: d };
                    }
                }
                Zwei { letzter } => {
                    let r = d / letzter;
                    if (r - 1.0).abs() > 0.02 {
                        eingabe::zoom((r * 1000.0) as u32, (a.0 + b.0) / 2, (a.1 + b.1) / 2);
                        self.zustand = Zwei { letzter: d };
                    }
                }
                Ziehen { letzt, .. } => {
                    eingabe::maus(letzt.0, letzt.1, 0);
                    self.zustand = Zwei { letzter: d };
                }
                Rand { .. } => {
                    eingabe::zurueck_zeigen(None);
                    self.zustand = Zwei { letzter: d };
                }
                Kopf { .. } => {
                    eingabe::verschieben_ende();
                    self.zustand = Zwei { letzter: d };
                }
                _ => self.zustand = Zwei { letzter: d },
            }
            return;
        }
        let f = p[0].or(p[1]);
        let weich = self.mit_schwung && !kern::thema::oldschool();
        self.zustand = match (self.zustand, f) {
            (Frei, None) => Frei,
            // Finger auf Seiten, die noch wandern: Sie hängen wieder an ihm
            (Frei, Some(q)) if eingabe::blatt_fassen(q.0, q.1) => {
                self.tempo = (0.0, 0.0);
                self.bewegt_ab = t;
                Blatt { start: q, letzt: q }
            }
            // H6: Finger auf einer rollenden Liste: Sie hängt an ihm, kein
            // Tippen
            (Frei, Some(q)) if eingabe::roll_fassen(q.0, q.1, t) == Griff::Angehalten => {
                self.tempo = (0.0, 0.0);
                self.bewegt_ab = t;
                Wischen { start: q, letzt: q, rolle: Zug::Beide, quer: false }
            }
            (Frei, Some(q)) => match eingabe::kopf_bei(q.0, q.1) {
                Some(slot) => {
                    // Titelleiste berühren aktiviert das Fenster (wie ein Klick darauf)
                    eingabe::aktivieren(slot);
                    eingabe::greifen(slot);
                    Kopf { slot, start: q, letzt: q, bewegt: false }
                }
                // Zeichenfläche (Malprogramm): sofort mit gedrückter Taste ziehen
                None if eingabe::zeichenflaeche_bei(q.0, q.1) => {
                    eingabe::maus(q.0, q.1, 1);
                    Ziehen { start: Some(q), letzt: q }
                }
                None => {
                    eingabe::maus(q.0, q.1, 0);
                    Unklar { start: q, t0: t }
                }
            },
            (Unklar { start, t0 }, Some(q)) => {
                let el = self.liegt.map_or(t.saturating_sub(t0), u64::from);
                if abstand(start, q) > SCHWELLE {
                    let (dx, dy) = (q.0 - start.0, (q.1 - start.1).abs());
                    let quer = dx.abs() > dy;
                    if el < TIPP_MS {
                        let dt = el.max(1) as f32;
                        self.tempo = (dx as f32 / dt, (q.1 - start.1) as f32 / dt);
                        self.bewegt_ab = t;
                    }
                    if el < TIPP_MS && start.0 < RAND && dx > 2 * dy && eingabe::zurueck_da() {
                        if weich && eingabe::blatt_zurueck(dx, t) {
                            Blatt { start, letzt: q }
                        } else {
                            eingabe::zurueck_zeigen(Some((start.1, dx)));
                            Rand { start, weg: dx }
                        }
                    } else if el < TIPP_MS && quer && weich && eingabe::blatt_ziehen(start, dx, t) {
                        Blatt { start, letzt: q }
                    } else if el < TIPP_MS {
                        let weg = (start.0 - q.0, start.1 - q.1);
                        let rolle = eingabe::roll_ziehen(q, weg, true, weich, t);
                        if let Some((x, y)) = rest(rolle, quer, weg) {
                            eingabe::scroll_px(x, y, true);
                        }
                        Wischen { start, letzt: q, rolle, quer }
                    } else {
                        eingabe::maus(start.0, start.1, 1);
                        eingabe::maus(q.0, q.1, 1);
                        Ziehen { start: None, letzt: q }
                    }
                } else if el >= HALTEN_MS {
                    self.lang_druecken(t, start);
                    Gehalten(start)
                } else {
                    Unklar { start, t0 }
                }
            }
            (Unklar { start, .. }, None) => {
                match self.liegt {
                    // Die Verbindung riss ab: Was es werden sollte, ist offen
                    Some(crate::fern::WEG) => {}
                    // Das Halten kam erst mit dem Loslassen an
                    Some(l) if u64::from(l) >= HALTEN_MS => self.lang_druecken(t, start),
                    _ => self.klick(t, start),
                }
                Frei
            }
            // Z130: Der eine Finger ist weg, das war ein Tipp; der andere kann
            // noch alles werden. (Welcher liegt, sagt seine Lage.)
            (Paar { start, t0 }, Some(q)) => {
                let bleibt = usize::from(abstand(q, start[1]) < abstand(q, start[0]));
                if t.saturating_sub(t0[1 - bleibt]) < HALTEN_MS {
                    self.klick(t, start[1 - bleibt]);
                }
                // lag er schon lange, wird daraus kein langer Druck mehr
                if t.saturating_sub(t0[bleibt]) >= HALTEN_MS { Gehalten(q) } else { Unklar { start: start[bleibt], t0: t0[bleibt] } }
            }
            (Paar { start, t0 }, None) => {
                for (p, ab) in start.into_iter().zip(t0) {
                    if t.saturating_sub(ab) < HALTEN_MS {
                        self.klick(t, p);
                    }
                }
                Frei
            }
            (Wischen { start, letzt, mut rolle, mut quer }, Some(q)) => {
                self.tempo_messen(t, letzt, q);
                let (dx, dy) = (q.0 - start.0, q.1 - start.1);
                if abstand(start, letzt) <= SCHWELLE && abstand(start, q) > SCHWELLE {
                    // aus dem Schwung gegriffen: Erst jetzt steht fest, wohin
                    quer = dx.abs() > dy.abs();
                }
                // Seiten lassen sich auch jetzt noch greifen (eben zeichnete
                // ihr Programm), solange es nicht selbst geblättert hat
                if quer && weich && dx.abs() > dy.abs() && (SCHWELLE + 1..5 * SCROLL_SCHRITT).contains(&dx.abs()) && eingabe::blatt_ziehen(start, dx, t) {
                    self.zustand = Blatt { start, letzt: q };
                    return;
                }
                if q != letzt {
                    if rolle != Zug::Nichts {
                        rolle = eingabe::roll_ziehen(q, (start.0 - q.0, start.1 - q.1), false, weich, t);
                    }
                    if let Some((x, y)) = rest(rolle, quer, (letzt.0 - q.0, letzt.1 - q.1)) {
                        eingabe::scroll_px(x, y, false);
                    }
                }
                Wischen { start, letzt: q, rolle, quer }
            }
            (Wischen { rolle: Zug::Hoch | Zug::Beide, .. }, None) => {
                let bewegt = weich && t.saturating_sub(self.bewegt_ab) <= 60;
                let v = |v: f32| if bewegt && v.abs() >= ROLLE_AB { (-v).clamp(-SCHWUNG_MAX, SCHWUNG_MAX) } else { 0.0 };
                eingabe::roll_los((v(self.tempo.0), v(self.tempo.1)), t);
                Frei
            }
            (Wischen { start, .. }, None) => {
                // nur die Hauptrichtung, und nur, wenn der Finger bis zuletzt
                // in Bewegung war
                let (vx, vy) = self.tempo;
                let v = if vx.abs() > vy.abs() { (vx, 0.0) } else { (0.0, vy) };
                let schnell = v.0.abs().max(v.1.abs());
                // nur Listen rollen aus, nicht Blättern, Lenken, Entsperren
                let rollt = weich && eingabe::rollt_aus(start.0, start.1);
                if rollt && schnell >= SCHWUNG_AB && t.saturating_sub(self.bewegt_ab) <= 60 {
                    let k = (SCHWUNG_MAX / schnell).min(1.0);
                    self.lauf = Some(Lauf { v: (v.0 * k, v.1 * k), rest: (0.0, 0.0), t });
                }
                Frei
            }
            (Blatt { start, letzt }, Some(q)) => {
                self.tempo_messen(t, letzt, q);
                // (ist sein Fenster weg, schiebt er nichts mehr)
                if eingabe::blatt_ziehen(start, q.0 - start.0, t) { Blatt { start, letzt: q } } else { Auslaufen }
            }
            (Blatt { .. }, None) => {
                let v = if t.saturating_sub(self.bewegt_ab) <= 60 { self.tempo.0.clamp(-SCHWUNG_MAX, SCHWUNG_MAX) } else { 0.0 };
                eingabe::blatt_los(v, t);
                Frei
            }
            (Rand { start, .. }, Some(q)) => {
                let weg = (q.0 - start.0).max(0);
                // (eben wusste sein Programm noch nicht, was darauf liegt)
                if weich && weg < 5 * SCROLL_SCHRITT && eingabe::blatt_zurueck(weg, t) {
                    eingabe::zurueck_zeigen(None);
                    self.zustand = Blatt { start, letzt: q };
                    return;
                }
                eingabe::zurueck_zeigen(Some((start.1, weg)));
                Rand { start, weg }
            }
            (Rand { weg, .. }, None) => {
                eingabe::zurueck_zeigen(None);
                if weg >= kern::fenster::ZURUECK_WEG {
                    eingabe::zurueck();
                }
                Frei
            }
            (Ziehen { start, .. }, Some(q)) => {
                eingabe::maus(q.0, q.1, 1);
                Ziehen { start: start.filter(|&s| abstand(s, q) <= SCHWELLE), letzt: q }
            }
            (Ziehen { letzt, .. }, None) => {
                eingabe::maus(letzt.0, letzt.1, 0);
                Frei
            }
            (Kopf { slot, start, letzt, bewegt }, Some(q)) => {
                let weg = abstand(start, q);
                if q != letzt && (weg > ZITTERN || letzt != start) {
                    eingabe::verschieben(slot, q.0 - letzt.0, q.1 - letzt.1);
                    Kopf { slot, start, letzt: q, bewegt: bewegt || weg > SCHWELLE }
                } else {
                    Kopf { slot, start, letzt, bewegt }
                }
            }
            (Kopf { slot, start, letzt, bewegt }, None) => {
                if !bewegt && letzt != start {
                    eingabe::verschieben(slot, start.0 - letzt.0, start.1 - letzt.1);
                }
                // (erst jetzt: Auch das Zurücklegen eben zählte als Ziehen)
                eingabe::verschieben_ende();
                if !bewegt {
                    // Tippen auf den Kopf aktiviert; zweimal kurz = maximieren
                    eingabe::maus(start.0, start.1, 1);
                    self.offen = Some((t + KLICK_MS, start));
                    match self.letzter_kopf_tipp {
                        Some((t1, s1)) if s1 == slot && t.saturating_sub(t1) <= DOPPEL_MS => {
                            eingabe::maximieren(slot);
                            self.letzter_kopf_tipp = None;
                        }
                        _ => self.letzter_kopf_tipp = Some((t, slot)),
                    }
                }
                Frei
            }
            (Gehalten(_), Some(q)) => Gehalten(q),
            (Gehalten(_), None) => Frei,
            (Zwei { .. } | Auslaufen | Selbst { .. }, Some(_)) => Auslaufen,
            (Zwei { .. } | Auslaufen | Selbst { .. }, None) => Frei,
        };
    }

    fn touchpad(&mut self, t: u64, p: [Option<(i32, i32)>; 2]) {
        let (zx, zy) = eingabe::zeiger();
        if let (Some(a), Some(b)) = (p[0], p[1]) {
            let m = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
            self.tp = match self.tp {
                Tp::Zwei { mitte, rest } => {
                    let dy = m.1 - mitte.1 + rest.1;
                    let s = -dy / SCROLL_SCHRITT;
                    if s != 0 {
                        eingabe::scroll(0, s);
                    }
                    Tp::Zwei { mitte: m, rest: (0, dy + s * SCROLL_SCHRITT) }
                }
                Tp::Auf { ziehen: true, .. } => {
                    eingabe::maus(zx, zy, 0);
                    Tp::Zwei { mitte: m, rest: (0, 0) }
                }
                _ => Tp::Zwei { mitte: m, rest: (0, 0) },
            };
            return;
        }
        let f = p[0].or(p[1]);
        self.tp = match (self.tp, f) {
            (Tp::Frei, None) => Tp::Frei,
            (Tp::Frei, Some(q)) => {
                // gleich nach einem Tippen wieder aufsetzen = Ziehen
                let ziehen = t.saturating_sub(self.letzter_tp_tipp) <= DOPPEL_MS && self.letzter_tp_tipp > 0;
                if ziehen {
                    if let Some((_, o)) = self.offen.take() {
                        eingabe::maus(o.0, o.1, 0);
                    }
                    eingabe::maus(zx, zy, 1);
                }
                Tp::Auf { letzt: q, start: q, t0: t, ziehen, bewegt: false, rest: (0, 0) }
            }
            (Tp::Auf { letzt, start, t0, ziehen, bewegt, rest }, Some(q)) => {
                let (dx, dy) = ((q.0 - letzt.0) * TP_FAKTOR + rest.0, (q.1 - letzt.1) * TP_FAKTOR + rest.1);
                let (mx, my) = (dx / 10, dy / 10);
                if mx != 0 || my != 0 {
                    eingabe::maus(zx + mx, zy + my, u32::from(ziehen));
                }
                let bewegt = bewegt || abstand(start, q) > SCHWELLE;
                if !bewegt && !ziehen && t.saturating_sub(t0) >= HALTEN_MS {
                    eingabe::maus(zx, zy, 2);
                    self.offen = Some((t + KLICK_MS, (zx, zy)));
                    Tp::Gehalten
                } else {
                    Tp::Auf { letzt: q, start, t0, ziehen, bewegt, rest: (dx - mx * 10, dy - my * 10) }
                }
            }
            (Tp::Auf { ziehen: true, .. }, None) => {
                eingabe::maus(zx, zy, 0);
                self.letzter_tp_tipp = 0;
                Tp::Frei
            }
            (Tp::Auf { bewegt, t0, .. }, None) => {
                if !bewegt && t.saturating_sub(t0) < HALTEN_MS {
                    eingabe::maus(zx, zy, 1);
                    self.offen = Some((t + KLICK_MS, (zx, zy)));
                    self.letzter_tp_tipp = t;
                }
                Tp::Frei
            }
            (Tp::Gehalten, Some(_)) => Tp::Gehalten,
            (Tp::Gehalten | Tp::Zwei { .. }, None) => Tp::Frei,
            (Tp::Zwei { .. }, Some(_)) => Tp::Gehalten,
        };
    }
}
